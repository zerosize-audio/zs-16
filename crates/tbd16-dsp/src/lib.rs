//! Safe Rust bridge to the upstream `dadamachines/ctag-tbd` C++ DSP engine (GrooveBoxRack and the
//! other CTAG sound processors), compiled from `vendor/ctag-tbd` by `build.rs`.
//!
//! Threading: the C++ side is internally synchronised (see `cpp/ctag_ffi.h`). Sample-ROM / kit /
//! user-WAV / sdcard-root state is process-global and shared by every [`CtagEngine`] in the
//! process; changing it (e.g. [`CtagEngine::set_active_sample_kit`]) briefly silences all
//! instances, never blocks their audio threads, and is race-free.

use std::ffi::{CStr, CString};
use std::os::raw::{c_char, c_float, c_int};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

pub const CTAG_NATIVE_SAMPLE_RATE: f32 = 44_100.0;
pub const CTAG_BLOCK_FRAMES: usize = 32;

/// Version of the external DSP module ABI (see [`ExternalDspModule`]) this crate implements.
pub const TBD_DSP_ABI_VERSION: u32 = 1;

/// Environment variable that points discovery at an `sdcard_image` (or a directory containing one).
const SDCARD_ENV: &str = "TBD16_SDCARD_ROOT";
/// File whose presence identifies an `sdcard_image` directory.
const SDCARD_MARKER: &str = "factory/synthdefinitions.json";

/// Hard cap for queued MIDI bytes (pre-allocated; the audio thread never reallocates).
const MAX_PENDING_MIDI: usize = 8192;
/// Part of [`MAX_PENDING_MIDI`] that only note-offs / all-notes-off / sustain-off may use.
const MIDI_RESERVED_FOR_RELEASES: usize = 1024;
/// MIDI bytes handed to one 32-frame native block (CTAG's `ProcessData::midi_bytes` holds 400).
const MIDI_BYTES_PER_BLOCK: usize = 384;
/// Private status byte for 14-bit controller values (0xF4 is undefined in MIDI). The C++ side
/// strips these messages out before the engine parses the rest.
const CC14_STATUS: u8 = 0xF4;

#[repr(C)]
struct CtagEngineHandle {
    _private: [u8; 0],
}

extern "C" {
    fn ctag_set_sdcard_root(path: *const c_char) -> c_int;
    fn ctag_load_sample_rom(srom_path: *const c_char) -> c_int;
    fn ctag_refresh_sample_rom() -> c_int;
    fn ctag_set_active_sample_kit(kit_index: i32) -> c_int;
    fn ctag_register_user_wav(
        sample_slot: u32,
        wav_path: *const c_char,
        nsamples: u32,
        data_offset: u32,
        display_name: *const c_char,
    ) -> c_int;
    fn ctag_get_sample_rom_slice_count() -> u32;
    fn ctag_get_sample_kits_json() -> *const c_char;
    fn ctag_get_module_path() -> *const c_char;
    fn ctag_get_plugin_count() -> usize;
    fn ctag_get_plugin_id(index: usize) -> *const c_char;

    fn ctag_engine_create(
        sdcard_root: *const c_char,
        srom_path: *const c_char,
    ) -> *mut CtagEngineHandle;
    fn ctag_engine_destroy(h: *mut CtagEngineHandle);

    fn ctag_engine_load_plugin(h: *mut CtagEngineHandle, plugin_id: *const c_char) -> c_int;
    fn ctag_engine_get_active_plugin_id(h: *mut CtagEngineHandle) -> *const c_char;
    fn ctag_engine_is_groovebox(h: *mut CtagEngineHandle) -> c_int;

    fn ctag_engine_get_params_json(h: *mut CtagEngineHandle) -> *const c_char;
    fn ctag_engine_get_presets_json(h: *mut CtagEngineHandle) -> *const c_char;
    fn ctag_engine_set_param(
        h: *mut CtagEngineHandle,
        param_id: *const c_char,
        value: i32,
    ) -> c_int;
    fn ctag_engine_load_preset(h: *mut CtagEngineHandle, preset_num: i32) -> c_int;
    fn ctag_engine_apply_params_json(h: *mut CtagEngineHandle, json_str: *const c_char) -> c_int;

    fn ctag_engine_set_track_machine(
        h: *mut CtagEngineHandle,
        track_idx: u8,
        machine_id: *const c_char,
        vol_mult: c_float,
    ) -> c_int;
    fn ctag_engine_set_track_mute(h: *mut CtagEngineHandle, track_idx: u8, muted: u8) -> c_int;
    fn ctag_engine_set_track_bank(h: *mut CtagEngineHandle, track_idx: u8, bank_idx: u16) -> c_int;

    fn ctag_engine_process_block32(
        h: *mut CtagEngineHandle,
        buf_interleaved_32x2: *mut c_float,
        cv4: *const c_float,
        trig2: *const u8,
        midi_bytes: *const u8,
        midi_len: u32,
        tempo_bpm_x100: u32,
        quantum: u8,
    );
}

/// Copies a C string returned by the FFI (thread-local buffer, valid until the next call of the
/// same function on this thread) into an owned `String`.
///
/// # Safety
/// `ptr` must be null or point to a NUL-terminated string that stays valid during this call.
unsafe fn owned_c_string(ptr: *const c_char, fallback: &str) -> String {
    if ptr.is_null() {
        return fallback.to_string();
    }
    // SAFETY: guaranteed by the caller.
    unsafe { CStr::from_ptr(ptr) }
        .to_string_lossy()
        .into_owned()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CtagParamSpec {
    pub id: String,
    pub name: String,
    pub min: i32,
    pub max: i32,
    pub current: i32,
    pub hint: String,
}

/// Output guard shared with the native path (mirrors the C++ guard in
/// `ctag_engine_process_block32`): NaN/Inf/absurd values become 0, values beyond +-1.5 are
/// soft-clipped with `tanh`.
fn sanitize_output(buf: &mut [f32]) {
    for x in buf {
        let v = *x;
        *x = if !v.is_finite() || v.abs() > 1e6 {
            0.0
        } else if v.abs() > 1.5 {
            v.tanh()
        } else {
            v
        };
    }
}

/// `uint32_t tbd_dsp_abi_version(void)` exported by external DSP modules.
pub type ExternalAbiVersionFn = unsafe extern "C" fn() -> u32;

/// Optional C ABI for hot-loadable external dynamic firmware DSP libraries (.dylib/.so/.dll)
pub type ExternalProcessFn = unsafe extern "C" fn(
    buf_interleaved_32x2: *mut f32,
    cv4: *const f32,
    trig2: *const u8,
    midi_bytes: *const u8,
    midi_len: u32,
    tempo_bpm_x100: u32,
);

/// A hot-loadable external DSP module (`.dylib` / `.so` / `.dll`) that replaces the built-in
/// CTAG sound processor of a [`CtagEngine`].
///
/// # Module ABI, version 1 ([`TBD_DSP_ABI_VERSION`])
///
/// The library must export these unmangled C symbols:
///
/// ```c
/// // Must return 1. Libraries without this symbol, or returning another value, are refused.
/// uint32_t tbd_dsp_abi_version(void);
///
/// void tbd16_firmware_process_block32(
///     float         *buf_interleaved_32x2, // in/out: 32 interleaved stereo frames (64 floats)
///     const float   *cv4,                  // 4 CV values in [-1, 1], never NULL
///     const uint8_t *trig2,                // 2 trigger states (0/1), never NULL
///     const uint8_t *midi_bytes,           // NULL when midi_len == 0
///     uint32_t       midi_len,             // <= 384; only complete MIDI messages
///     uint32_t       tempo_bpm_x100);      // e.g. 12000 for 120.00 BPM
/// ```
///
/// Contract:
/// * Audio runs at 44.1 kHz in fixed 32-frame blocks; the host resamples.
/// * `tbd16_firmware_process_block32` is called on the realtime audio thread: it must not block,
///   allocate unboundedly or let an exception/panic unwind across the C boundary.
/// * The output is sanitised by the host (NaN/Inf -> 0, soft clip above +-1.5).
/// * The library is unloaded when the module is replaced or the engine is dropped; it must not
///   leave threads or callbacks running.
pub struct ExternalDspModule {
    // `_lib` must outlive every call through `process_fn`; both are owned (and dropped) together.
    process_fn: ExternalProcessFn,
    _lib: libloading::Library,
    pub path: PathBuf,
    pub name: String,
}

impl ExternalDspModule {
    pub fn load(path: &Path) -> Result<Self, String> {
        // SAFETY: loading a library runs its initialisers; the user explicitly chose this file.
        let lib = unsafe { libloading::Library::new(path) }.map_err(|e| {
            format!(
                "Failed to load dynamic firmware library '{}': {e}",
                path.display()
            )
        })?;

        // SAFETY: the symbol type matches the documented module ABI.
        let version_fn: ExternalAbiVersionFn = unsafe { lib.get::<ExternalAbiVersionFn>(b"tbd_dsp_abi_version\0") }
            .map(|sym| *sym)
            .map_err(|e| {
                format!(
                    "'{}' is not a TBD DSP module: missing exported symbol 'tbd_dsp_abi_version' \
                     (modules must export `uint32_t tbd_dsp_abi_version(void)` returning {TBD_DSP_ABI_VERSION}): {e}",
                    path.display()
                )
            })?;
        // SAFETY: ABI-conforming modules implement this as a trivial getter.
        let version = unsafe { version_fn() };
        if version != TBD_DSP_ABI_VERSION {
            return Err(format!(
                "'{}' implements TBD DSP module ABI version {version}, but this build supports version {TBD_DSP_ABI_VERSION}",
                path.display()
            ));
        }

        // SAFETY: the symbol type matches the documented module ABI (version checked above).
        let process_fn: ExternalProcessFn =
            unsafe { lib.get::<ExternalProcessFn>(b"tbd16_firmware_process_block32\0") }
                .map(|sym| *sym)
                .map_err(|e| {
                    format!(
                        "Dynamic library '{}' missing symbol 'tbd16_firmware_process_block32': {e}",
                        path.display()
                    )
                })?;
        let name = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("ExternalFW")
            .to_string();
        Ok(Self {
            process_fn,
            _lib: lib,
            path: path.to_path_buf(),
            name,
        })
    }

    pub fn process_block32(
        &self,
        buf: &mut [f32; CTAG_BLOCK_FRAMES * 2],
        cv: &[f32; 4],
        trig: &[u8; 2],
        midi: &[u8],
        tempo_bpm_x100: u32,
    ) {
        let (midi_ptr, midi_len) = if midi.is_empty() {
            (std::ptr::null(), 0)
        } else {
            (midi.as_ptr(), midi.len() as u32)
        };
        // SAFETY: all pointers are valid for the sizes documented in the module ABI, and the
        // library stays loaded for the lifetime of `self`.
        unsafe {
            (self.process_fn)(
                buf.as_mut_ptr(),
                cv.as_ptr(),
                trig.as_ptr(),
                midi_ptr,
                midi_len,
                tempo_bpm_x100,
            );
        }
        sanitize_output(buf);
    }
}

fn collect_param_specs(items: &[serde_json::Value], out: &mut Vec<CtagParamSpec>) {
    for item in items {
        if let Some(children) = item.get("params").and_then(|v| v.as_array()) {
            collect_param_specs(children, out);
            continue;
        }
        let Some(id) = item.get("id").and_then(|v| v.as_str()) else {
            continue;
        };
        let is_bool = item.get("type").and_then(|v| v.as_str()) == Some("bool");
        let int =
            |key: &str, default: i64| item.get(key).and_then(|v| v.as_i64()).unwrap_or(default);
        let (min, max) = if is_bool {
            (0, 1)
        } else {
            (int("min", 0) as i32, int("max", 4095) as i32)
        };
        out.push(CtagParamSpec {
            id: id.to_string(),
            name: item
                .get("name")
                .and_then(|v| v.as_str())
                .unwrap_or(id)
                .to_string(),
            min,
            max,
            current: int("current", 0) as i32,
            hint: item
                .get("hint")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string(),
        });
    }
}

/// `base/sdcard_image` or `base` itself, if it holds an sdcard image.
fn sdcard_dir_in(base: &Path) -> Option<PathBuf> {
    let nested = base.join("sdcard_image");
    if nested.join(SDCARD_MARKER).is_file() {
        Some(nested)
    } else if base.join(SDCARD_MARKER).is_file() {
        Some(base.to_path_buf())
    } else {
        None
    }
}

fn sample_rom_in(base: &Path) -> Option<PathBuf> {
    [
        base.join("tools/sample-tools/sample-rom.tbd"),
        base.join("sample-rom.tbd"),
    ]
    .into_iter()
    .find(|p| p.is_file())
}

/// Per-user data directories searched by [`discover_default_assets`].
fn user_data_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    let home = std::env::var_os("HOME")
        .filter(|h| !h.is_empty())
        .or_else(|| std::env::var_os("USERPROFILE").filter(|h| !h.is_empty()))
        .map(PathBuf::from);

    if cfg!(target_os = "windows") {
        if let Some(appdata) = std::env::var_os("APPDATA").filter(|a| !a.is_empty()) {
            dirs.push(PathBuf::from(appdata).join("zerosize-audio").join("ZS-16"));
        }
    }
    if let Some(h) = &home {
        if cfg!(target_os = "macos") {
            dirs.push(h.join("Library/Application Support/zerosize-audio/ZS-16"));
        }
        dirs.push(h.join(".zs-16"));
    }
    if cfg!(all(unix, not(target_os = "macos"))) {
        match std::env::var_os("XDG_DATA_HOME").filter(|x| !x.is_empty()) {
            Some(xdg) => dirs.push(PathBuf::from(xdg).join("zerosize-audio/ZS-16")),
            None => {
                if let Some(h) = &home {
                    dirs.push(h.join(".local/share/zerosize-audio/ZS-16"));
                }
            }
        }
    }
    dirs
}

/// Discovers bundled `sdcard_image` and `sample-rom.tbd` directories across `TBD16_SDCARD_ROOT`,
/// the plugin bundle's Resources (`.vst3`/`.clap`/`.component`), the working directory and
/// per-user data directories (plus the source workspace in debug builds).
pub fn discover_default_assets() -> (Option<PathBuf>, Option<PathBuf>) {
    let mut candidates: Vec<PathBuf> = Vec::new();

    if let Some(env_root) = std::env::var_os(SDCARD_ENV).filter(|v| !v.is_empty()) {
        candidates.push(PathBuf::from(env_root));
    }

    // First check the loaded plugin shared library's own bundle (works inside Logic/Ableton/auval!)
    // SAFETY: returns a process-lifetime NUL-terminated string (or null).
    let mod_path = unsafe { owned_c_string(ctag_get_module_path(), "") };
    if !mod_path.is_empty() {
        let mod_path = PathBuf::from(mod_path);
        if let Some(bin_dir) = mod_path.parent() {
            if let Some(contents_dir) = bin_dir.parent() {
                candidates.push(contents_dir.join("Resources"));
                candidates.push(contents_dir.join("Resources/ctag-tbd"));
            }
            candidates.push(bin_dir.to_path_buf());
        }
    }

    if let Ok(exe) = std::env::current_exe() {
        // Inside macOS bundle: Contents/MacOS/<bin> -> Contents/Resources/
        if let Some(bin_dir) = exe.parent() {
            if let Some(contents_dir) = bin_dir.parent() {
                candidates.push(contents_dir.join("Resources"));
                candidates.push(contents_dir.join("Resources/ctag-tbd"));
            }
            candidates.push(bin_dir.to_path_buf());
        }
    }

    // Source-workspace fallback for local development only: release binaries must not embed (or
    // probe) the builder's absolute path.
    #[cfg(debug_assertions)]
    {
        let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        if let Some(ws_root) = manifest_dir.parent().and_then(|p| p.parent()) {
            candidates.push(ws_root.join("vendor/ctag-tbd"));
        }
    }

    if let Ok(cwd) = std::env::current_dir() {
        candidates.push(cwd.join("vendor/ctag-tbd"));
        candidates.push(cwd.clone());
    }

    candidates.extend(user_data_dirs());

    let mut found_sd: Option<PathBuf> = None;
    let mut found_srom: Option<PathBuf> = None;
    for base in &candidates {
        if found_sd.is_none() {
            found_sd = sdcard_dir_in(base);
        }
        if found_srom.is_none() {
            found_srom = sample_rom_in(base);
        }
        if found_sd.is_some() && found_srom.is_some() {
            break;
        }
    }

    (found_sd, found_srom)
}

/// Returns all compiled CTAG sound processor IDs from `dadamachines/ctag-tbd`.
pub fn available_plugin_ids() -> Vec<String> {
    // SAFETY: plain getters over a static, NUL-terminated id table.
    let count = unsafe { ctag_get_plugin_count() };
    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        let ptr = unsafe { ctag_get_plugin_id(i) };
        if !ptr.is_null() {
            if let Ok(s) = unsafe { CStr::from_ptr(ptr) }.to_str() {
                out.push(s.to_string());
            }
        }
    }
    out
}

/// Length of the MIDI segment starting at `bytes[0]`: one status (or stray data) byte plus the
/// data bytes that follow it. Running-status runs form one segment.
fn midi_segment_len(bytes: &[u8]) -> usize {
    1 + bytes[1..].iter().take_while(|&&b| b < 0x80).count()
}

/// Messages that must never be dropped, because losing them leaves notes hanging: note-off,
/// note-on with velocity 0, all-sound-off / all-notes-off / sustain-off CCs and system reset.
fn midi_is_release(seg: &[u8]) -> bool {
    let status = seg[0];
    if status < 0x80 {
        return false;
    }
    let data = &seg[1..];
    match status & 0xF0 {
        0x80 => true,
        0x90 => data.as_chunks::<2>().0.iter().any(|&[_, vel]| vel == 0),
        0xB0 => data
            .as_chunks::<2>()
            .0
            .iter()
            .any(|&[cc, val]| matches!(cc, 120 | 123) || (cc == 64 && val < 64)),
        _ => status == 0xFF,
    }
}

fn midi_is_note_on(seg: &[u8]) -> bool {
    seg[0] & 0xF0 == 0x90 && !midi_is_release(seg)
}

/// Pending raw MIDI for the native engine. Bounded, allocation-free after construction, never
/// drops releases while anything else can be dropped, and drains in whole messages.
#[derive(Debug)]
struct MidiQueue {
    buf: Vec<u8>,
}

impl MidiQueue {
    fn new() -> Self {
        Self {
            buf: Vec::with_capacity(MAX_PENDING_MIDI),
        }
    }

    fn push(&mut self, bytes: &[u8]) {
        if self.buf.len() + bytes.len() <= MAX_PENDING_MIDI - MIDI_RESERVED_FOR_RELEASES {
            self.buf.extend_from_slice(bytes);
            return;
        }
        // Slow path: queue is (nearly) full. Keep releases, drop note-ons and other messages.
        let mut rest = bytes;
        while !rest.is_empty() {
            let (seg, tail) = rest.split_at(midi_segment_len(rest));
            rest = tail;
            if seg.len() > MIDI_BYTES_PER_BLOCK {
                continue; // can never be delivered in one block
            }
            if midi_is_release(seg) {
                while self.buf.len() + seg.len() > MAX_PENDING_MIDI && self.evict_one() {}
                if self.buf.len() + seg.len() <= MAX_PENDING_MIDI {
                    self.buf.extend_from_slice(seg);
                }
            } else if self.buf.len() + seg.len() <= MAX_PENDING_MIDI - MIDI_RESERVED_FOR_RELEASES {
                self.buf.extend_from_slice(seg);
            }
        }
    }

    /// Removes the oldest queued note-on (or, failing that, any non-release message).
    fn evict_one(&mut self) -> bool {
        let mut victim: Option<(usize, usize)> = None;
        let mut pos = 0;
        while pos < self.buf.len() {
            let seg = &self.buf[pos..pos + midi_segment_len(&self.buf[pos..])];
            if midi_is_note_on(seg) {
                victim = Some((pos, seg.len()));
                break;
            }
            if victim.is_none() && !midi_is_release(seg) {
                victim = Some((pos, seg.len()));
            }
            pos += seg.len();
        }
        match victim {
            Some((start, len)) => {
                self.buf.drain(start..start + len);
                true
            }
            None => false,
        }
    }

    /// Moves at most [`MIDI_BYTES_PER_BLOCK`] bytes of whole messages into `out`.
    fn drain_block(&mut self, out: &mut [u8; MIDI_BYTES_PER_BLOCK]) -> usize {
        // A single message longer than a block (huge SysEx) can never be delivered intact.
        while !self.buf.is_empty() {
            let first = midi_segment_len(&self.buf);
            if first <= MIDI_BYTES_PER_BLOCK {
                break;
            }
            self.buf.drain(..first);
        }
        let mut take = 0;
        while take < self.buf.len() {
            let n = midi_segment_len(&self.buf[take..]);
            if take + n > MIDI_BYTES_PER_BLOCK {
                break;
            }
            take += n;
        }
        out[..take].copy_from_slice(&self.buf[..take]);
        self.buf.drain(..take);
        take
    }

    #[cfg(test)]
    fn bytes(&self) -> &[u8] {
        &self.buf
    }
}

pub struct CtagEngine {
    raw: *mut CtagEngineHandle,
    external_module: Option<ExternalDspModule>,
    sdcard_root: Option<PathBuf>,
    srom_path: Option<PathBuf>,
    startup_warnings: Vec<String>,
    host_sample_rate: f32,
    // Fixed 32-frame native accumulation & resampling state
    in_fifo: Vec<[f32; 2]>,
    out_fifo: Vec<[f32; 2]>,
    out_fifo_pos: usize,
    resample_phase: f64,
    prev_out: [f32; 2],
    curr_out: [f32; 2],
    pending_midi: MidiQueue,
}

// SAFETY: `raw` is an exclusively owned handle to a C++ object whose entry points are internally
// synchronised (per-instance mutexes plus a process-wide reader/writer lock for shared sample
// state, see cpp/ctag_ffi.h), so the handle may be used and destroyed from any thread. All other
// fields are Send. `CtagEngine` is intentionally not `Sync`.
unsafe impl Send for CtagEngine {}

impl Drop for CtagEngine {
    fn drop(&mut self) {
        if !self.raw.is_null() {
            // SAFETY: `raw` came from ctag_engine_create and is destroyed exactly once; `&mut self`
            // guarantees no other call on it is in flight.
            unsafe { ctag_engine_destroy(self.raw) };
            self.raw = std::ptr::null_mut();
        }
    }
}

fn path_to_cstring(p: &Path, what: &str) -> Result<CString, String> {
    CString::new(p.to_string_lossy().as_bytes())
        .map_err(|_| format!("Invalid {what} path: {}", p.display()))
}

impl CtagEngine {
    /// Creates an engine and loads the default GrooveBoxRack processor.
    ///
    /// `None` paths are discovered with [`discover_default_assets`]. Returns `Err` only for fatal
    /// failures (the native engine or its memory arena could not be allocated). Missing or invalid
    /// assets and a failing default plugin are reported through [`Self::startup_warnings`].
    pub fn new(sdcard_root: Option<&Path>, srom_path: Option<&Path>) -> Result<Self, String> {
        let mut warnings = Vec::new();
        let (default_sd, default_rom) = discover_default_assets();

        let sd = match sdcard_root {
            Some(p) => {
                let resolved = sdcard_dir_in(p);
                if resolved.is_none() {
                    warnings.push(format!(
                        "sdcard root '{}' is not an sdcard_image (no {SDCARD_MARKER} in it or in its \
                         sdcard_image/ subfolder); it was ignored, so plugin presets, kits and samples may be missing",
                        p.display()
                    ));
                }
                resolved
            }
            None => {
                if default_sd.is_none() {
                    warnings.push(format!(
                        "sdcard_image assets not found (set {SDCARD_ENV} or install them next to the plugin \
                         or in the user data folder); plugin presets, kits and samples are unavailable"
                    ));
                }
                default_sd
            }
        };
        let rom = match srom_path {
            Some(p) if p.is_file() => Some(p.to_path_buf()),
            Some(p) => {
                warnings.push(format!(
                    "sample ROM '{}' not found; it was ignored and the emulated sample flash stays empty",
                    p.display()
                ));
                None
            }
            None => {
                if default_rom.is_none() {
                    warnings.push(
                        "sample-rom.tbd not found; the emulated sample flash is empty (reads return silence)".to_string(),
                    );
                }
                default_rom
            }
        };

        let c_sd = sd
            .as_deref()
            .map(|p| path_to_cstring(p, "sdcard"))
            .transpose()?;
        let c_rom = rom
            .as_deref()
            .map(|p| path_to_cstring(p, "sample ROM"))
            .transpose()?;

        // SAFETY: both arguments are null or valid NUL-terminated strings for the call duration.
        let raw = unsafe {
            ctag_engine_create(
                c_sd.as_ref().map_or(std::ptr::null(), |s| s.as_ptr()),
                c_rom.as_ref().map_or(std::ptr::null(), |s| s.as_ptr()),
            )
        };
        if raw.is_null() {
            return Err(
                "Failed to initialize native ctag-tbd DSP engine (out of memory)".to_string(),
            );
        }

        let mut engine = Self {
            raw,
            external_module: None,
            sdcard_root: sd,
            srom_path: rom,
            startup_warnings: Vec::new(),
            host_sample_rate: CTAG_NATIVE_SAMPLE_RATE,
            in_fifo: Vec::with_capacity(CTAG_BLOCK_FRAMES),
            out_fifo: Vec::with_capacity(CTAG_BLOCK_FRAMES),
            out_fifo_pos: 0,
            resample_phase: 0.0,
            prev_out: [0.0, 0.0],
            curr_out: [0.0, 0.0],
            pending_midi: MidiQueue::new(),
        };

        if let Some(root) = &engine.sdcard_root {
            if engine.sample_rom_slice_count() == 0 {
                warnings.push(format!(
                    "no sample kits could be loaded from '{}' (user/kits or factory/kits sample_rom.json); \
                     sample-based tracks will be silent",
                    root.display()
                ));
            }
        }

        // Default TBD-16 firmware is GrooveBoxRack
        if let Err(e) = engine.load_plugin("GrooveBoxRack") {
            warnings.push(format!(
                "default processor GrooveBoxRack failed to load ({e}); no sound until another plugin is loaded"
            ));
        }

        for w in &warnings {
            eprintln!("[tbd16-dsp] warning: {w}");
        }
        engine.startup_warnings = warnings;
        Ok(engine)
    }

    /// Non-fatal problems found while creating the engine (missing assets, default plugin failed
    /// to load, ...), as human-readable messages. Empty when everything was found.
    pub fn startup_warnings(&self) -> &[String] {
        &self.startup_warnings
    }

    pub fn sdcard_root(&self) -> Option<&Path> {
        self.sdcard_root.as_deref()
    }

    pub fn sample_rom_path(&self) -> Option<&Path> {
        self.srom_path.as_deref()
    }

    pub fn set_sample_rate(&mut self, sr: f32) {
        if sr > 8000.0 && sr < 384_000.0 {
            self.host_sample_rate = sr;
        }
    }

    /// Switches the process-global sdcard root (`path` or `path/sdcard_image`) and reloads the
    /// sample kits from it. Affects every engine in the process; already loaded processors keep
    /// their parameter/preset files until they are reloaded.
    pub fn set_sdcard_root(&mut self, path: &Path) -> Result<(), String> {
        let resolved = sdcard_dir_in(path).ok_or_else(|| {
            format!(
                "'{}' is not an sdcard_image (no {SDCARD_MARKER} in it or in its sdcard_image/ subfolder)",
                path.display()
            )
        })?;
        let c = path_to_cstring(&resolved, "sdcard")?;
        // SAFETY: valid NUL-terminated string for the duration of the call.
        let rc = unsafe { ctag_set_sdcard_root(c.as_ptr()) };
        if rc != 0 {
            return Err(format!("Failed to set sdcard root (code {rc})"));
        }
        self.sdcard_root = Some(resolved);
        Ok(())
    }

    pub fn load_sample_rom(&mut self, path: &Path) -> Result<(), String> {
        if !path.exists() {
            return Err(format!("Sample ROM not found: {}", path.display()));
        }
        let c = path_to_cstring(path, "sample ROM")?;
        // SAFETY: valid NUL-terminated string for the duration of the call.
        let rc = unsafe { ctag_load_sample_rom(c.as_ptr()) };
        if rc != 0 {
            return Err(format!("Failed to load sample ROM (code {rc})"));
        }
        self.srom_path = Some(path.to_path_buf());
        // Reload active plugin so ctagSampleRom refreshes headers from newly loaded flash image
        let active = self.active_plugin_id();
        if !active.is_empty() && self.external_module.is_none() {
            let _ = self.load_plugin(&active);
        }
        Ok(())
    }

    pub fn refresh_sample_rom(&mut self) {
        // SAFETY: no arguments; internally synchronised.
        unsafe {
            ctag_refresh_sample_rom();
        }
    }

    pub fn set_active_sample_kit(&mut self, kit_index: i32) -> Result<(), String> {
        // SAFETY: no pointers; internally synchronised.
        let rc = unsafe { ctag_set_active_sample_kit(kit_index) };
        if rc != 0 {
            return Err(format!("Failed to switch sample kit {kit_index}"));
        }
        Ok(())
    }

    pub fn register_user_wav(
        &mut self,
        sample_slot: u32,
        wav_path: &Path,
        nsamples: u32,
        data_offset: u32,
        display_name: &str,
    ) -> Result<(), String> {
        let c_path = path_to_cstring(wav_path, "WAV")?;
        let c_name = CString::new(display_name).map_err(|_| "Invalid sample name".to_string())?;
        // SAFETY: valid NUL-terminated strings for the duration of the call.
        let rc = unsafe {
            ctag_register_user_wav(
                sample_slot,
                c_path.as_ptr(),
                nsamples,
                data_offset,
                c_name.as_ptr(),
            )
        };
        if rc != 0 {
            return Err(format!("Failed to register WAV sample (code {rc})"));
        }
        Ok(())
    }

    pub fn sample_rom_slice_count(&self) -> u32 {
        // SAFETY: no arguments; internally synchronised.
        unsafe { ctag_get_sample_rom_slice_count() }
    }

    pub fn sample_kits_json(&self) -> String {
        // SAFETY: thread-local result, copied before any further FFI call on this thread.
        unsafe { owned_c_string(ctag_get_sample_kits_json(), "{}") }
    }

    /// Loads a built-in CTAG sound processor. This instance outputs silence while it loads.
    pub fn load_plugin(&mut self, plugin_id: &str) -> Result<(), String> {
        self.external_module = None;
        let c = CString::new(plugin_id).map_err(|_| "Invalid plugin id".to_string())?;
        // SAFETY: `raw` is valid for the lifetime of self; `c` is NUL-terminated.
        let rc = unsafe { ctag_engine_load_plugin(self.raw, c.as_ptr()) };
        if rc != 0 {
            return Err(format!(
                "Failed to load CTAG plugin '{plugin_id}' (code {rc})"
            ));
        }
        Ok(())
    }

    pub fn load_external_module(&mut self, path: &Path) -> Result<String, String> {
        let module = ExternalDspModule::load(path)?;
        let name = module.name.clone();
        self.external_module = Some(module);
        Ok(name)
    }

    pub fn active_plugin_id(&self) -> String {
        if let Some(ext) = &self.external_module {
            return format!("EXT:{}", ext.name);
        }
        // SAFETY: thread-local result, copied immediately.
        unsafe { owned_c_string(ctag_engine_get_active_plugin_id(self.raw), "") }
    }

    pub fn is_groovebox(&self) -> bool {
        // SAFETY: `raw` is valid for the lifetime of self.
        self.external_module.is_none() && unsafe { ctag_engine_is_groovebox(self.raw) } != 0
    }

    pub fn get_params_json(&self) -> String {
        // SAFETY: thread-local result, copied immediately.
        unsafe { owned_c_string(ctag_engine_get_params_json(self.raw), "{}") }
    }

    /// Every leaf parameter of the loaded plugin, walking nested groups in order. Booleans
    /// report a 0..=1 range.
    pub fn get_param_specs(&self) -> Vec<CtagParamSpec> {
        let json = self.get_params_json();
        let Ok(val) = serde_json::from_str::<serde_json::Value>(&json) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        if let Some(params) = val.get("params").and_then(|v| v.as_array()) {
            collect_param_specs(params, &mut out);
        }
        out
    }

    pub fn get_presets_json(&self) -> String {
        // SAFETY: thread-local result, copied immediately.
        unsafe { owned_c_string(ctag_engine_get_presets_json(self.raw), "[]") }
    }

    /// Queues a parameter change; it takes effect at the start of the next 32-frame block (or
    /// immediately before the next parameter/preset read). Never silences audio. Ids shorter
    /// than 64 bytes are passed without allocating on the Rust side.
    pub fn set_param(&mut self, param_id: &str, value: i32) -> Result<(), String> {
        let bytes = param_id.as_bytes();
        if bytes.contains(&0) {
            return Err("Invalid param id".to_string());
        }
        let mut stack = [0u8; 64];
        let heap;
        let ptr = if bytes.len() < stack.len() {
            stack[..bytes.len()].copy_from_slice(bytes);
            stack.as_ptr() as *const c_char
        } else {
            heap = CString::new(param_id).map_err(|_| "Invalid param id".to_string())?;
            heap.as_ptr()
        };
        // SAFETY: `raw` is valid; `ptr` is NUL-terminated and outlives the call.
        let rc = unsafe { ctag_engine_set_param(self.raw, ptr, value) };
        if rc != 0 {
            return Err(format!("set_param('{param_id}') failed ({rc})"));
        }
        Ok(())
    }

    pub fn load_preset(&mut self, preset_num: i32) -> Result<(), String> {
        // SAFETY: `raw` is valid for the lifetime of self.
        let rc = unsafe { ctag_engine_load_preset(self.raw, preset_num) };
        if rc != 0 {
            return Err(format!("load_preset({preset_num}) failed ({rc})"));
        }
        Ok(())
    }

    /// Queues `{"params":[{"id":..,"current":..,"cv":..,"trig":..}]}` like [`Self::set_param`].
    pub fn apply_params_json(&mut self, json: &str) -> Result<(), String> {
        let c = CString::new(json).map_err(|_| "Invalid JSON string".to_string())?;
        // SAFETY: `raw` is valid; `c` is NUL-terminated.
        let rc = unsafe { ctag_engine_apply_params_json(self.raw, c.as_ptr()) };
        if rc != 0 {
            return Err(format!("apply_params_json failed ({rc})"));
        }
        Ok(())
    }

    pub fn set_track_machine(
        &mut self,
        track: u8,
        machine_id: &str,
        vol_mult: f32,
    ) -> Result<(), String> {
        let c = CString::new(machine_id).map_err(|_| "Invalid machine id".to_string())?;
        // SAFETY: `raw` is valid; `c` is NUL-terminated.
        let rc = unsafe { ctag_engine_set_track_machine(self.raw, track, c.as_ptr(), vol_mult) };
        if rc != 0 {
            return Err(format!(
                "set_track_machine({track}, '{machine_id}') failed ({rc})"
            ));
        }
        Ok(())
    }

    pub fn set_track_mute(&mut self, track: u8, muted: bool) -> Result<(), String> {
        // SAFETY: `raw` is valid for the lifetime of self.
        let rc = unsafe { ctag_engine_set_track_mute(self.raw, track, u8::from(muted)) };
        if rc != 0 {
            return Err(format!("set_track_mute({track}) failed ({rc})"));
        }
        Ok(())
    }

    pub fn set_track_bank(&mut self, track: u8, bank: u16) -> Result<(), String> {
        // SAFETY: `raw` is valid for the lifetime of self.
        let rc = unsafe { ctag_engine_set_track_bank(self.raw, track, bank) };
        if rc != 0 {
            return Err(format!("set_track_bank({track}) failed ({rc})"));
        }
        Ok(())
    }

    /// Queues raw MIDI bytes for the next native block (see [`Self::process_stereo`] for timing).
    ///
    /// The queue is bounded (8192 bytes, never reallocated). When it is full,
    /// note-ons and other messages are dropped, but note-offs (0x8n, 0x9n with velocity 0),
    /// all-notes-off / all-sound-off / sustain-off CCs and system reset are always kept, evicting
    /// queued note-ons if necessary, so overflow cannot cause stuck notes. Send whole messages.
    pub fn queue_midi(&mut self, bytes: &[u8]) {
        self.pending_midi.push(bytes);
    }

    /// Bytes queued by [`Self::queue_midi`] and [`Self::queue_cc14`] that the next block has not
    /// consumed yet. For tests and diagnostics.
    pub fn queued_midi(&self) -> &[u8] {
        &self.pending_midi.buf
    }

    /// Queues a 14-bit (0..=16383) value for groovebox controller `ctrl` on `channel`, the
    /// resolution "nrpm" machine parameters take. Ordered with the other queued MIDI.
    pub fn queue_cc14(&mut self, channel: u8, ctrl: u8, value: u16) {
        let v = value.min(16383);
        self.pending_midi.push(&[
            CC14_STATUS,
            channel & 0x0F,
            ctrl & 0x7F,
            (v >> 7) as u8,
            (v & 0x7F) as u8,
        ]);
    }

    pub fn process_block32(
        &mut self,
        buf: &mut [f32; CTAG_BLOCK_FRAMES * 2],
        cv: &[f32; 4],
        trig: &[u8; 2],
        midi: &[u8],
        tempo_bpm: f32,
        quantum: u8,
    ) {
        let tempo_x100 = (tempo_bpm.clamp(30.0, 300.0) * 100.0).round() as u32;
        if let Some(ext) = &self.external_module {
            // External modules get plain MIDI only.
            let mut plain = [0u8; MIDI_BYTES_PER_BLOCK];
            let mut n = 0;
            let mut rest = midi;
            while !rest.is_empty() {
                let (seg, tail) = rest.split_at(midi_segment_len(rest));
                rest = tail;
                if seg[0] != CC14_STATUS && n + seg.len() <= plain.len() {
                    plain[n..n + seg.len()].copy_from_slice(seg);
                    n += seg.len();
                }
            }
            ext.process_block32(buf, cv, trig, &plain[..n], tempo_x100);
            return;
        }
        // SAFETY: `raw` is valid; buffer sizes match the C contract (64 floats, 4 floats,
        // 2 bytes, `midi.len()` bytes or null).
        unsafe {
            ctag_engine_process_block32(
                self.raw,
                buf.as_mut_ptr(),
                cv.as_ptr(),
                trig.as_ptr(),
                if midi.is_empty() {
                    std::ptr::null()
                } else {
                    midi.as_ptr()
                },
                midi.len() as u32,
                tempo_x100,
                quantum,
            );
        }
    }

    /// Returns the next native-rate output frame, running a new 32-frame block whenever the
    /// previous one is used up. Block boundaries therefore lie on a fixed grid counted from the
    /// first frame ever processed, regardless of how callers slice their buffers; `in_fifo`,
    /// `out_fifo` and the MIDI queue carry all state between calls.
    fn pull_native_sample(
        &mut self,
        in_sample: [f32; 2],
        cv: &[f32; 4],
        trig: &[u8; 2],
        tempo_bpm: f32,
        quantum: u8,
    ) -> [f32; 2] {
        if self.out_fifo_pos >= self.out_fifo.len() {
            self.out_fifo.clear();
            self.out_fifo_pos = 0;

            let mut block = [0.0f32; CTAG_BLOCK_FRAMES * 2];
            for i in 0..CTAG_BLOCK_FRAMES {
                let s = self.in_fifo.get(i).copied().unwrap_or(in_sample);
                block[i * 2] = s[0];
                block[i * 2 + 1] = s[1];
            }
            self.in_fifo.clear();

            let mut midi_copy = [0u8; MIDI_BYTES_PER_BLOCK];
            let midi_len = self.pending_midi.drain_block(&mut midi_copy);
            self.process_block32(
                &mut block,
                cv,
                trig,
                &midi_copy[..midi_len],
                tempo_bpm,
                quantum,
            );

            for &frame in block.as_chunks::<2>().0 {
                self.out_fifo.push(frame);
            }
        }
        let out = self.out_fifo[self.out_fifo_pos];
        self.out_fifo_pos += 1;
        out
    }

    /// Processes an arbitrary-length stereo DAW buffer in place at the host sample rate.
    /// When `host_sample_rate == 44100`, runs native 32-frame blocks without resampling;
    /// otherwise linear-resamples between 44.1 kHz and the host rate.
    ///
    /// # Sub-slices and sample-accurate MIDI
    /// Slices may have any length (1..=8192, not necessarily a multiple of 32) and may be passed
    /// back to back; the output is identical to processing the concatenation in one call. To place
    /// MIDI accurately, split the host block at event offsets and call [`Self::queue_midi`]
    /// followed by `process_stereo` for each sub-slice.
    ///
    /// # Latency
    /// The engine works in fixed 32-frame native blocks, so there is an inherent latency of one
    /// block:
    /// * audio input reaches the output 31 native frames later (constant);
    /// * MIDI queued before frame `t` is delivered with the block that starts at the next 32-frame
    ///   grid boundary `>= t`, i.e. 0..=31 native frames late; events within the same 32-frame
    ///   cell are delivered together at the start of that block.
    ///
    /// At other host rates the resampler adds up to one native frame of interpolation delay.
    pub fn process_stereo(
        &mut self,
        left: &mut [f32],
        right: &mut [f32],
        cv: &[f32; 4],
        trig: &[u8; 2],
        tempo_bpm: f32,
        quantum: u8,
    ) {
        let n = left.len().min(right.len());
        if n == 0 {
            return;
        }

        let ratio = (CTAG_NATIVE_SAMPLE_RATE as f64) / (self.host_sample_rate as f64);
        if (ratio - 1.0).abs() < 1e-4 {
            for i in 0..n {
                let s_in = [left[i], right[i]];
                if self.in_fifo.len() < CTAG_BLOCK_FRAMES {
                    self.in_fifo.push(s_in);
                }
                let out = self.pull_native_sample(s_in, cv, trig, tempo_bpm, quantum);
                left[i] = out[0];
                right[i] = out[1];
            }
        } else {
            for i in 0..n {
                let s_in = [left[i], right[i]];
                self.resample_phase += ratio;
                while self.resample_phase >= 1.0 {
                    self.resample_phase -= 1.0;
                    self.prev_out = self.curr_out;
                    if self.in_fifo.len() < CTAG_BLOCK_FRAMES {
                        self.in_fifo.push(s_in);
                    }
                    self.curr_out = self.pull_native_sample(s_in, cv, trig, tempo_bpm, quantum);
                }
                let frac = self.resample_phase as f32;
                left[i] = self.prev_out[0] + (self.curr_out[0] - self.prev_out[0]) * frac;
                right[i] = self.prev_out[1] + (self.curr_out[1] - self.prev_out[1]) * frac;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_compiled_ctag_plugins() {
        let ids = available_plugin_ids();
        assert!(ids.len() >= 40, "expected >=40 plugins, got {}", ids.len());
        assert!(
            ids.iter().any(|s| s == "GrooveBoxRack"),
            "GrooveBoxRack missing!"
        );
    }

    #[test]
    fn groovebox_produces_real_audio_on_midi_trigger() {
        let mut eng = CtagEngine::new(None, None).expect("engine create");
        assert!(eng.is_groovebox());
        eng.set_track_machine(0, "db", 1.0).expect("set kick");
        eng.set_track_machine(2, "ds", 1.0).expect("set snare");
        eng.set_track_machine(8, "td3", 1.0).expect("set bass");

        // Trigger Kick (ch 9 note 36), Snare (ch 9 note 38), Bass (ch 0 note 48)
        eng.queue_midi(&[0x99, 36, 120, 0x99, 38, 110, 0x90, 48, 100]);

        let mut left = vec![0.0f32; 1024];
        let mut right = vec![0.0f32; 1024];
        eng.process_stereo(&mut left, &mut right, &[0.0; 4], &[0; 2], 120.0, 4);

        let peak_l = left.iter().fold(0.0f32, |a, &b| a.max(b.abs()));
        let peak_r = right.iter().fold(0.0f32, |a, &b| a.max(b.abs()));
        assert!(
            peak_l > 0.05 && peak_r > 0.05,
            "expected audible output, got L={peak_l} R={peak_r}"
        );
    }

    #[test]
    fn groovebox_param_specs_include_nested_groups() {
        let eng = CtagEngine::new(None, None).expect("engine create");
        let specs = eng.get_param_specs();
        assert!(specs.len() > 600, "got {} specs", specs.len());
        let lev = specs.iter().find(|p| p.id == "ch1_lev").expect("ch1_lev");
        assert_eq!((lev.min, lev.max), (0, 4095));
        let mute = specs.iter().find(|p| p.id == "ch1_mute").expect("ch1_mute");
        assert_eq!((mute.min, mute.max), (0, 1));
    }

    #[test]
    fn cc14_reaches_the_rack_and_leaves_following_midi_intact() {
        let render = |value: u16| {
            let mut eng = CtagEngine::new(None, None).expect("engine create");
            eng.set_track_machine(0, "db", 1.0).expect("set kick");
            // Kick base frequency is controller 8 on channel 10 (index 9), base CC 0.
            eng.queue_cc14(9, 8, value);
            eng.queue_midi(&[0x99, 36, 120]);
            let mut left = vec![0.0f32; 2048];
            let mut right = vec![0.0f32; 2048];
            eng.process_stereo(&mut left, &mut right, &[0.0; 4], &[0; 2], 120.0, 4);
            left
        };
        let low = render(0);
        let high = render(16383);
        let peak = |b: &[f32]| b.iter().fold(0.0f32, |a, &x| a.max(x.abs()));
        assert!(
            peak(&low) > 0.01 && peak(&high) > 0.01,
            "kick must still sound"
        );
        let diff: f32 = low.iter().zip(&high).map(|(a, b)| (a - b).abs()).sum();
        assert!(
            diff > 1.0,
            "base frequency must change the sound (diff {diff})"
        );
    }

    #[test]
    fn can_hot_switch_to_standalone_ctag_plugin() {
        let mut eng = CtagEngine::new(None, None).expect("engine create");
        let ids = available_plugin_ids();
        let target = ids
            .iter()
            .find(|id| {
                id.as_str() == "Braids" || id.as_str() == "Plaits" || id.as_str() == "MIPlaits"
            })
            .cloned()
            .unwrap_or_else(|| {
                ids.iter()
                    .find(|id| id.as_str() != "GrooveBoxRack")
                    .unwrap()
                    .clone()
            });

        eng.load_plugin(&target).expect("load plugin");
        assert_eq!(eng.active_plugin_id(), target);
        let specs = eng.get_param_specs();
        assert!(!specs.is_empty(), "expected parameter specs for {target}");
    }

    #[test]
    fn invalid_explicit_assets_become_startup_warnings_not_errors() {
        let bad_sd = Path::new("/nonexistent/tbd16-test/sdcard_image");
        let bad_rom = Path::new("/nonexistent/tbd16-test/sample-rom.tbd");
        let eng =
            CtagEngine::new(Some(bad_sd), Some(bad_rom)).expect("missing assets must not be fatal");
        let w = eng.startup_warnings();
        assert!(
            w.iter()
                .any(|m| m.contains("/nonexistent/tbd16-test/sdcard_image")),
            "no sdcard warning in {w:?}"
        );
        assert!(
            w.iter()
                .any(|m| m.contains("/nonexistent/tbd16-test/sample-rom.tbd")),
            "no sample ROM warning in {w:?}"
        );
        assert!(eng.sdcard_root().is_none());
        assert!(eng.sample_rom_path().is_none());
    }

    /// Finds `"current"` of parameter `id` anywhere in the (possibly grouped) params tree.
    fn param_current(json: &str, id: &str) -> Option<i64> {
        fn walk(v: &serde_json::Value, id: &str) -> Option<i64> {
            let params = v.get("params")?.as_array()?;
            params.iter().find_map(|p| {
                if p.get("id").and_then(|x| x.as_str()) == Some(id) {
                    p.get("current").and_then(|c| c.as_i64())
                } else {
                    walk(p, id)
                }
            })
        }
        walk(&serde_json::from_str(json).ok()?, id)
    }

    #[test]
    fn queued_params_are_visible_to_readers_and_apply_json_rejects_garbage() {
        let mut eng = CtagEngine::new(None, None).expect("engine create");
        eng.set_param("sum_lev", 1234).expect("set_param");
        assert_eq!(
            param_current(&eng.get_params_json(), "sum_lev"),
            Some(1234),
            "queued param not flushed before read"
        );

        eng.apply_params_json(r#"{"params":[{"id":"sum_lev","current":777}]}"#)
            .expect("apply json");
        assert_eq!(param_current(&eng.get_params_json(), "sum_lev"), Some(777));

        // Queued change followed by audio processing (applied at the start of the next block).
        eng.set_param("sum_lev", 555).expect("set_param");
        let (mut l, mut r) = (vec![0.0f32; 64], vec![0.0f32; 64]);
        eng.process_stereo(&mut l, &mut r, &[0.0; 4], &[0; 2], 120.0, 4);
        assert_eq!(param_current(&eng.get_params_json(), "sum_lev"), Some(555));

        assert!(eng.apply_params_json("not json").is_err());
        assert!(eng.apply_params_json(r#"{"nope":1}"#).is_err());
    }

    #[test]
    fn midi_overflow_keeps_note_offs_and_all_notes_off() {
        let mut q = MidiQueue::new();
        // Flood with note-ons far beyond capacity.
        for i in 0..5000u32 {
            q.push(&[0x90, (i % 128) as u8, 100]);
        }
        assert!(q.bytes().len() <= MAX_PENDING_MIDI);
        // Now more releases than the reserved headroom: every one must survive.
        let mut releases = Vec::new();
        for i in 0..600u32 {
            let msg = match i % 3 {
                0 => [0x80, (i % 128) as u8, 0],
                1 => [0x91, (i % 128) as u8, 0],
                _ => [0xB0, 123, 0],
            };
            releases.push(msg);
            q.push(&msg);
        }
        assert!(q.bytes().len() <= MAX_PENDING_MIDI);
        let mut segs = Vec::new();
        let b = q.bytes();
        let mut pos = 0;
        while pos < b.len() {
            let n = midi_segment_len(&b[pos..]);
            segs.push(b[pos..pos + n].to_vec());
            pos += n;
        }
        let kept: Vec<_> = segs
            .iter()
            .filter(|s| midi_is_release(s))
            .cloned()
            .collect();
        let expected: Vec<Vec<u8>> = releases.iter().map(|r| r.to_vec()).collect();
        assert_eq!(kept, expected, "releases dropped or reordered");
        // Further note-ons are refused while full.
        let before = q.bytes().len();
        q.push(&[0x90, 1, 1]);
        assert_eq!(q.bytes().len(), before);
    }

    #[test]
    fn midi_drain_never_splits_messages() {
        let mut q = MidiQueue::new();
        let mut sent = Vec::new();
        for i in 0..400u32 {
            let msg: Vec<u8> = match i % 4 {
                0 => vec![0x90, (i % 128) as u8, 100],
                1 => vec![0xC2, (i % 128) as u8],
                2 => vec![0xF8],
                _ => vec![0xE0, 0, 64],
            };
            sent.extend_from_slice(&msg);
            q.push(&msg);
        }
        // An oversized SysEx can never be delivered whole and is skipped.
        let mut sysex = vec![0xF0];
        sysex.extend(vec![0x11u8; MIDI_BYTES_PER_BLOCK + 10]);
        q.push(&sysex);
        q.push(&[0x80, 60, 0]);
        sent.extend_from_slice(&[0x80, 60, 0]);

        let mut got = Vec::new();
        let mut out = [0u8; MIDI_BYTES_PER_BLOCK];
        loop {
            let n = q.drain_block(&mut out);
            if n == 0 {
                break;
            }
            assert!(out[0] >= 0x80, "chunk starts mid-message");
            got.extend_from_slice(&out[..n]);
            // The next byte still queued (if any) must start a new message.
            if let Some(&next) = q.bytes().first() {
                assert!(next >= 0x80, "chunk ended mid-message");
            }
        }
        assert_eq!(got, sent);
    }

    #[test]
    fn external_module_without_abi_symbol_is_rejected() {
        let candidates: &[&str] = if cfg!(target_os = "macos") {
            &["/usr/lib/libz.1.dylib", "/usr/lib/libSystem.B.dylib"]
        } else if cfg!(target_os = "windows") {
            &["kernel32.dll"]
        } else {
            &["libz.so.1", "libm.so.6", "libc.so.6"]
        };
        let Some(result) = candidates
            .iter()
            .map(|p| ExternalDspModule::load(Path::new(p)))
            .find(|r| !matches!(r, Err(e) if e.starts_with("Failed to load")))
        else {
            eprintln!("no loadable system library found; skipping");
            return;
        };
        let err = result
            .err()
            .expect("library without ABI symbol must be refused");
        assert!(
            err.contains("tbd_dsp_abi_version"),
            "unexpected error: {err}"
        );
    }

    #[test]
    fn external_output_guard_matches_native_guard() {
        let mut buf = [f32::NAN, f32::INFINITY, -2e6, 3.0, -3.0, 0.5, -1.4, 1.5];
        sanitize_output(&mut buf);
        assert_eq!(&buf[..3], &[0.0, 0.0, 0.0]);
        assert!((buf[3] - 3.0f32.tanh()).abs() < 1e-6);
        assert!((buf[4] + 3.0f32.tanh()).abs() < 1e-6);
        assert_eq!(&buf[5..], &[0.5, -1.4, 1.5]);
    }

    /// Raw handle shared across test threads; the C++ side is internally synchronised.
    #[derive(Clone, Copy)]
    struct SharedHandle(*mut CtagEngineHandle);
    // SAFETY: test-only; every ctag_engine_* function except destroy is documented thread-safe,
    // and destroy happens after all threads are joined.
    unsafe impl Send for SharedHandle {}
    unsafe impl Sync for SharedHandle {}

    #[test]
    fn string_returning_ffi_is_safe_from_many_threads() {
        let eng = CtagEngine::new(None, None).expect("engine create");
        let h = SharedHandle(eng.raw);
        let param = CString::new("sum_lev").unwrap();

        std::thread::scope(|s| {
            for t in 0..6 {
                let param = &param;
                s.spawn(move || {
                    let h = h;
                    for i in 0..30 {
                        // SAFETY: valid handle (outlives the scope); results copied immediately.
                        unsafe {
                            let kits = owned_c_string(ctag_get_sample_kits_json(), "{}");
                            serde_json::from_str::<serde_json::Value>(&kits).expect("kits json");
                            let params = owned_c_string(ctag_engine_get_params_json(h.0), "{}");
                            serde_json::from_str::<serde_json::Value>(&params)
                                .expect("params json");
                            let presets = owned_c_string(ctag_engine_get_presets_json(h.0), "[]");
                            serde_json::from_str::<serde_json::Value>(&presets)
                                .expect("presets json");
                            assert_eq!(
                                owned_c_string(ctag_engine_get_active_plugin_id(h.0), ""),
                                "GrooveBoxRack"
                            );
                            let _ = owned_c_string(ctag_get_module_path(), "");
                            assert_eq!(ctag_engine_set_param(h.0, param.as_ptr(), t * 100 + i), 0);
                        }
                    }
                });
            }
            // Concurrent "audio thread".
            s.spawn(move || {
                let h = h;
                let mut buf = [0.0f32; 64];
                for _ in 0..500 {
                    // SAFETY: valid handle and buffer sizes.
                    unsafe {
                        ctag_engine_process_block32(
                            h.0,
                            buf.as_mut_ptr(),
                            std::ptr::null(),
                            std::ptr::null(),
                            std::ptr::null(),
                            0,
                            12000,
                            4,
                        );
                    }
                    assert!(buf.iter().all(|x| x.is_finite()));
                }
            });
        });
        drop(eng);
    }
}
