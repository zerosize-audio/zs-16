//! Native macOS editor: an AppKit `NSView` (`macos/tbd16_nsview.m`) that shows the panel as a
//! CALayer image. It uses no OpenGL, so it can't disturb the GL context of hosts such as VCV Rack.
//!
//! The view calls back into Rust on the main thread. Two things make that delicate:
//!
//! - A file dialog is modal and spins the run loop, so the redraw timer (and the host) keep
//!   running while a callback is still on the stack. The UI state lives in a `RefCell`, and a
//!   callback that finds it borrowed skips its work. Dialogs open with no borrow held.
//! - The host can close the editor inside that run loop. Every callback holds its own strong
//!   reference to the editor state, so the state outlives the window until the callback returns.

use std::cell::{Cell, RefCell};
use std::ffi::{c_char, c_void, CStr};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use nih_plug::prelude::*;
use parking_lot::Mutex;

use tbd16_core::{Tbd16Runtime, UiAction};
use tbd16_ui::{Tbd16HardwareController, UiInputEvent, EDITOR_HEIGHT, EDITOR_WIDTH};

use crate::editor_common;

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
    on_focus_lost: extern "C" fn(*mut c_void),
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

struct ViewState {
    runtime: Arc<Mutex<Tbd16Runtime>>,
    ui: RefCell<UiState>,
    dialog_open: Cell<bool>,
}

struct UiState {
    controller: Tbd16HardwareController,
}

impl ViewState {
    /// Runs `f` on the UI state, then applies the events it returns with the borrow released.
    /// Does nothing if a callback further up the stack holds the state.
    fn with_ui(&self, f: impl FnOnce(&mut UiState) -> Vec<UiInputEvent>) {
        let Ok(mut ui) = self.ui.try_borrow_mut() else {
            return;
        };
        let events = f(&mut ui);
        drop(ui);
        self.dispatch(events);
    }

    fn dispatch(&self, events: Vec<UiInputEvent>) {
        if events.is_empty() {
            return;
        }
        if let Some(action) = editor_common::apply_ui_events(&self.runtime, events) {
            self.pick_and_load(action);
        }
    }

    fn pick_and_load(&self, action: UiAction) {
        if self.dialog_open.replace(true) {
            return;
        }
        let picked = Tbd16HardwareController::pick_file_for_action(action);
        self.dialog_open.set(false);
        if let Some(path) = picked {
            editor_common::apply_ui_events(&self.runtime, [UiInputEvent::LoadFile(path)]);
        }
    }
}

/// Runs a callback from the view. `user_data` is the `Rc<ViewState>` pointer made in `spawn`.
fn enter<R: Default>(user_data: *mut c_void, f: impl FnOnce(&ViewState) -> R) -> R {
    if user_data.is_null() {
        return R::default();
    }
    let ptr = user_data as *const ViewState;
    // SAFETY: `ptr` comes from `Rc::into_raw` in `spawn`. `EditorHandle` owns that count and
    // releases it only after `tbd16_macos_view_destroy` has stopped the view from calling back,
    // so the count is at least 1 here. Taking a count of our own keeps the state alive until
    // this callback returns, even if the host closes the editor inside it.
    let state = unsafe {
        Rc::increment_strong_count(ptr);
        Rc::from_raw(ptr)
    };
    // A panic must not unwind into Objective-C.
    catch_unwind(AssertUnwindSafe(|| f(&state))).unwrap_or_else(|_| {
        nih_error!("ZS-16 editor callback panicked");
        R::default()
    })
}

extern "C" fn cb_on_tick(
    user_data: *mut c_void,
    out_rgba: *mut *const u8,
    out_w: *mut u32,
    out_h: *mut u32,
) -> i32 {
    enter(user_data, |state| {
        let Ok(mut ui) = state.ui.try_borrow_mut() else {
            return 0;
        };
        // If the audio thread holds the lock, redraw local changes (hover, presses) only.
        let snapshot = state.runtime.try_lock().map(|mut rt| rt.ui_snapshot());
        let size = ui.controller.canvas_size();
        let Some(rgba) = ui.controller.render_if_needed(snapshot) else {
            return 0;
        };
        // SAFETY: the out-pointers are the caller's locals. `rgba` points into the controller's
        // canvas, which nothing touches before the view copies it, straight after this returns.
        unsafe {
            *out_rgba = rgba.as_ptr();
            *out_w = size;
            *out_h = size;
        }
        1
    })
}

extern "C" fn cb_on_mouse_move(user_data: *mut c_void, nx: f32, ny: f32) {
    enter(user_data, |state| {
        state.with_ui(|ui| {
            ui.controller.on_mouse_move(nx, ny);
            Vec::new()
        })
    })
}

extern "C" fn cb_on_mouse_down(user_data: *mut c_void, nx: f32, ny: f32, click_count: i32) {
    enter(user_data, |state| {
        state.with_ui(|ui| ui.controller.on_mouse_down(nx, ny, click_count))
    })
}

extern "C" fn cb_on_mouse_drag(user_data: *mut c_void, nx: f32, ny: f32) {
    enter(user_data, |state| {
        state.with_ui(|ui| ui.controller.on_mouse_drag(nx, ny))
    })
}

extern "C" fn cb_on_mouse_up(user_data: *mut c_void) {
    enter(user_data, |state| {
        state.with_ui(|ui| ui.controller.on_mouse_up())
    })
}

extern "C" fn cb_on_scroll(user_data: *mut c_void, nx: f32, ny: f32, delta_y: f32) {
    enter(user_data, |state| {
        state.with_ui(|ui| ui.controller.on_scroll(nx, ny, delta_y))
    })
}

extern "C" fn cb_on_focus_lost(user_data: *mut c_void) {
    enter(user_data, |state| {
        state.with_ui(|ui| ui.controller.release_all_keys())
    })
}

extern "C" fn cb_on_key(user_data: *mut c_void, key_code: u16, is_down: i32) {
    let Some(code) = w3c_code(key_code) else {
        return;
    };
    enter(user_data, |state| {
        state.with_ui(|ui| ui.controller.on_key(code, is_down != 0))
    })
}

/// macOS virtual key code (a physical key position) to its W3C `KeyboardEvent.code` name.
fn w3c_code(key_code: u16) -> Option<&'static str> {
    Some(match key_code {
        0 => "KeyA",
        1 => "KeyS",
        2 => "KeyD",
        3 => "KeyF",
        4 => "KeyH",
        5 => "KeyG",
        6 => "KeyZ",
        7 => "KeyX",
        8 => "KeyC",
        9 => "KeyV",
        10 => "IntlBackslash",
        11 => "KeyB",
        12 => "KeyQ",
        13 => "KeyW",
        14 => "KeyE",
        15 => "KeyR",
        16 => "KeyY",
        17 => "KeyT",
        18 => "Digit1",
        19 => "Digit2",
        20 => "Digit3",
        21 => "Digit4",
        22 => "Digit6",
        23 => "Digit5",
        24 => "Equal",
        25 => "Digit9",
        26 => "Digit7",
        27 => "Minus",
        28 => "Digit8",
        29 => "Digit0",
        30 => "BracketRight",
        31 => "KeyO",
        32 => "KeyU",
        33 => "BracketLeft",
        34 => "KeyI",
        35 => "KeyP",
        36 => "Enter",
        37 => "KeyL",
        38 => "KeyJ",
        39 => "Quote",
        40 => "KeyK",
        41 => "Semicolon",
        42 => "Backslash",
        43 => "Comma",
        44 => "Slash",
        45 => "KeyN",
        46 => "KeyM",
        47 => "Period",
        48 => "Tab",
        49 => "Space",
        50 => "Backquote",
        51 => "Backspace",
        53 => "Escape",
        54 => "MetaRight",
        55 => "MetaLeft",
        56 => "ShiftLeft",
        58 => "AltLeft",
        59 => "ControlLeft",
        60 => "ShiftRight",
        61 => "AltRight",
        62 => "ControlRight",
        65 => "NumpadDecimal",
        67 => "NumpadMultiply",
        69 => "NumpadAdd",
        71 => "NumLock",
        75 => "NumpadDivide",
        76 => "NumpadEnter",
        78 => "NumpadSubtract",
        81 => "NumpadEqual",
        82 => "Numpad0",
        83 => "Numpad1",
        84 => "Numpad2",
        85 => "Numpad3",
        86 => "Numpad4",
        87 => "Numpad5",
        88 => "Numpad6",
        89 => "Numpad7",
        91 => "Numpad8",
        92 => "Numpad9",
        96 => "F5",
        97 => "F6",
        98 => "F7",
        99 => "F3",
        100 => "F8",
        101 => "F9",
        103 => "F11",
        109 => "F10",
        111 => "F12",
        114 => "Insert",
        115 => "Home",
        116 => "PageUp",
        117 => "Delete",
        118 => "F4",
        119 => "End",
        120 => "F2",
        121 => "PageDown",
        122 => "F1",
        123 => "ArrowLeft",
        124 => "ArrowRight",
        125 => "ArrowDown",
        126 => "ArrowUp",
        _ => return None,
    })
}

extern "C" fn cb_on_file_drop(user_data: *mut c_void, utf8_path: *const c_char) {
    if utf8_path.is_null() {
        return;
    }
    // SAFETY: the view passes a NUL-terminated UTF-8 string that lives for this call.
    let Ok(path) = unsafe { CStr::from_ptr(utf8_path) }.to_str() else {
        return;
    };
    let path = PathBuf::from(path);
    enter(user_data, |state| {
        state.dispatch(vec![UiInputEvent::LoadFile(path)])
    })
}

/// Context-menu item tags, as set in `tbd16_nsview.m`.
extern "C" fn cb_on_menu_action(user_data: *mut c_void, action_id: i32) {
    enter(user_data, |state| {
        let event = match action_id {
            1 => return state.pick_and_load(UiAction::OpenFirmwareFilePicker),
            2 => return state.pick_and_load(UiAction::OpenSampleRomFilePicker),
            3 => return state.pick_and_load(UiAction::OpenPresetFilePicker),
            6 => return state.pick_and_load(UiAction::OpenWavSampleFilePicker),
            4 => UiInputEvent::OpenCtagBrowser,
            5 => UiInputEvent::ResetGroovebox,
            7 => UiInputEvent::OpenSoundPresets,
            8 => UiInputEvent::OpenTrackKits,
            9 => UiInputEvent::OpenSdSamples,
            10 => UiInputEvent::SaveTrackPreset,
            11 => UiInputEvent::SaveUserKit,
            12 => UiInputEvent::ToggleInputSampling,
            13 => UiInputEvent::ToggleMidiOutAll,
            _ => return,
        };
        state.dispatch(vec![event]);
    })
}

struct EditorHandle {
    view: *mut c_void,
    state: *const ViewState,
}

// SAFETY: nih-plug creates and drops the handle on the host's GUI thread, the same thread the
// view calls back on, and never touches it from anywhere else. `Editor::spawn` needs `Send`
// only because its return type is shared across all editor backends.
unsafe impl Send for EditorHandle {}

impl Drop for EditorHandle {
    fn drop(&mut self) {
        if !self.view.is_null() {
            // SAFETY: `view` came from `tbd16_macos_view_create` and is destroyed only here.
            // Afterwards the view makes no more callbacks.
            unsafe { tbd16_macos_view_destroy(self.view) };
        }
        // SAFETY: releases the count `spawn` took with `Rc::into_raw`. A callback still running
        // (one inside a modal dialog) holds its own count.
        unsafe { drop(Rc::from_raw(self.state)) };
    }
}

pub struct MacosTbd16Editor {
    runtime: Arc<Mutex<Tbd16Runtime>>,
}

impl MacosTbd16Editor {
    pub fn new(runtime: Arc<Mutex<Tbd16Runtime>>) -> Self {
        Self { runtime }
    }
}

impl Editor for MacosTbd16Editor {
    fn spawn(
        &self,
        parent: ParentWindowHandle,
        _context: Arc<dyn GuiContext>,
    ) -> Box<dyn std::any::Any + Send> {
        let state = Rc::into_raw(Rc::new(ViewState {
            runtime: self.runtime.clone(),
            ui: RefCell::new(UiState {
                controller: Tbd16HardwareController::with_user_keymap(),
            }),
            dialog_open: Cell::new(false),
        }));

        let view = match parent {
            ParentWindowHandle::AppKitNsView(parent_nsview) => {
                let callbacks = Tbd16ViewCallbacks {
                    user_data: state as *mut c_void,
                    on_tick: cb_on_tick,
                    on_mouse_move: cb_on_mouse_move,
                    on_mouse_down: cb_on_mouse_down,
                    on_mouse_drag: cb_on_mouse_drag,
                    on_mouse_up: cb_on_mouse_up,
                    on_scroll: cb_on_scroll,
                    on_key: cb_on_key,
                    on_focus_lost: cb_on_focus_lost,
                    on_file_drop: cb_on_file_drop,
                    on_menu_action: cb_on_menu_action,
                };
                // SAFETY: the host hands us a live NSView; the view takes the callbacks by value.
                unsafe {
                    tbd16_macos_view_create(parent_nsview, EDITOR_WIDTH, EDITOR_HEIGHT, callbacks)
                }
            }
            _ => std::ptr::null_mut(),
        };
        if view.is_null() {
            nih_error!("ZS-16: the host did not provide an NSView; the editor stays empty");
        }

        Box::new(EditorHandle { view, state })
    }

    fn size(&self) -> (u32, u32) {
        (EDITOR_WIDTH, EDITOR_HEIGHT)
    }

    fn set_scale_factor(&self, _factor: f32) -> bool {
        // The view scales its layer itself.
        true
    }

    fn param_value_changed(&self, _id: &str, _normalized_value: f32) {}
    fn param_modulation_changed(&self, _id: &str, _modulation_offset: f32) {}
    fn param_values_changed(&self) {}
}
