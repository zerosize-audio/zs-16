use std::ffi::{CStr, CString};
use std::os::raw::{c_char, c_float, c_int};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

pub const CTAG_NATIVE_SAMPLE_RATE: f32 = 44_100.0;
pub const CTAG_BLOCK_FRAMES: usize = 32;

#[repr(C)]
struct CtagEngineHandle {
    _private: [u8; 0],
}

extern "C" {
    fn ctag_set_sdcard_root(path: *const c_char);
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

    fn ctag_engine_create(sdcard_root: *const c_char, srom_path: *const c_char) -> *mut CtagEngineHandle;
    fn ctag_engine_destroy(h: *mut CtagEngineHandle);

    fn ctag_engine_load_plugin(h: *mut CtagEngineHandle, plugin_id: *const c_char) -> c_int;
    fn ctag_engine_get_active_plugin_id(h: *mut CtagEngineHandle) -> *const c_char;
    fn ctag_engine_is_groovebox(h: *mut CtagEngineHandle) -> c_int;

    fn ctag_engine_get_params_json(h: *mut CtagEngineHandle) -> *const c_char;
    fn ctag_engine_get_presets_json(h: *mut CtagEngineHandle) -> *const c_char;
    fn ctag_engine_set_param(h: *mut CtagEngineHandle, param_id: *const c_char, value: i32) -> c_int;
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

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CtagParamSpec {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub min: i32,
    #[serde(default = "default_max")]
    pub max: i32,
    #[serde(default)]
    pub current: i32,
    #[serde(default)]
    pub hint: String,
}

fn default_max() -> i32 {
    4095
}

/// Optional C ABI for hot-loadable external dynamic firmware DSP libraries (.dylib/.so)
pub type ExternalProcessFn = unsafe extern "C" fn(
    buf_interleaved_32x2: *mut f32,
    cv4: *const f32,
    trig2: *const u8,
    midi_bytes: *const u8,
    midi_len: u32,
    tempo_bpm_x100: u32,
);

pub struct ExternalDspModule {
    _lib: libloading::Library,
    process_fn: ExternalProcessFn,
    pub path: PathBuf,
    pub name: String,
}

unsafe impl Send for ExternalDspModule {}

impl ExternalDspModule {
    pub fn load(path: &Path) -> Result<Self, String> {
        unsafe {
            let lib = libloading::Library::new(path)
                .map_err(|e| format!("Failed to load dynamic firmware library: {e}"))?;
            let sym: libloading::Symbol<ExternalProcessFn> = lib
                .get(b"tbd16_firmware_process_block32\0")
                .map_err(|e| {
                    format!("Dynamic library missing symbol 'tbd16_firmware_process_block32': {e}")
                })?;
            let process_fn = *sym;
            let name = path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("ExternalFW")
                .to_string();
            Ok(Self {
                _lib: lib,
                process_fn,
                path: path.to_path_buf(),
                name,
            })
        }
    }

    pub fn process_block32(
        &self,
        buf: &mut [f32; CTAG_BLOCK_FRAMES * 2],
        cv: &[f32; 4],
        trig: &[u8; 2],
        midi: &[u8],
        tempo_bpm_x100: u32,
    ) {
        unsafe {
            (self.process_fn)(
                buf.as_mut_ptr(),
                cv.as_ptr(),
                trig.as_ptr(),
                midi.as_ptr(),
                midi.len() as u32,
                tempo_bpm_x100,
            );
        }
    }
}

/// Discovers bundled `sdcard_image` and `sample-rom.tbd` directories across dev workspace,
/// macOS `.vst3`/`.clap`/`.component` bundle Resources, and standard user locations.
pub fn discover_default_assets() -> (Option<PathBuf>, Option<PathBuf>) {
    let mut candidates: Vec<PathBuf> = Vec::new();

    if let Ok(env_root) = std::env::var("TBD16_SDCARD_ROOT") {
        candidates.push(PathBuf::from(env_root));
    }

    // First check the loaded plugin shared library's own bundle (works inside Logic/Ableton/auval!)
    let mod_ptr = unsafe { ctag_get_module_path() };
    if !mod_ptr.is_null() {
        if let Ok(mod_str) = unsafe { CStr::from_ptr(mod_ptr) }.to_str() {
            if !mod_str.is_empty() {
                let mod_path = PathBuf::from(mod_str);
                if let Some(macos_dir) = mod_path.parent() {
                    if let Some(contents_dir) = macos_dir.parent() {
                        candidates.push(contents_dir.join("Resources"));
                        candidates.push(contents_dir.join("Resources/ctag-tbd"));
                    }
                    candidates.push(macos_dir.to_path_buf());
                }
            }
        }
    }

    if let Ok(exe) = std::env::current_exe() {
        // Inside macOS bundle: Contents/MacOS/<bin> -> Contents/Resources/
        if let Some(macos_dir) = exe.parent() {
            if let Some(contents_dir) = macos_dir.parent() {
                candidates.push(contents_dir.join("Resources"));
                candidates.push(contents_dir.join("Resources/ctag-tbd"));
            }
            candidates.push(macos_dir.to_path_buf());
        }
    }

    // Compile-time workspace path fallback (for local development & standalone testing)
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    if let Some(ws_root) = manifest_dir.parent().and_then(|p| p.parent()) {
        candidates.push(ws_root.join("vendor/ctag-tbd"));
    }

    if let Ok(cwd) = std::env::current_dir() {
        candidates.push(cwd.join("vendor/ctag-tbd"));
        candidates.push(cwd.clone());
    }

    if let Ok(home) = std::env::var("HOME") {
        let h = PathBuf::from(home);
        candidates.push(h.join("Library/Application Support/zerosize-audio/ZS-16"));
        candidates.push(h.join(".zs-16"));
    }

    let mut found_sd: Option<PathBuf> = None;
    let mut found_srom: Option<PathBuf> = None;

    for base in &candidates {
        if found_sd.is_none() {
            let sd1 = base.join("sdcard_image");
            if sd1.join("factory/synthdefinitions.json").exists() {
                found_sd = Some(sd1);
            } else if base.join("factory/synthdefinitions.json").exists() {
                found_sd = Some(base.clone());
            }
        }
        if found_srom.is_none() {
            let rom1 = base.join("tools/sample-tools/sample-rom.tbd");
            let rom2 = base.join("sample-rom.tbd");
            if rom1.exists() {
                found_srom = Some(rom1);
            } else if rom2.exists() {
                found_srom = Some(rom2);
            }
        }
    }

    (found_sd, found_srom)
}

/// Returns all compiled CTAG sound processor IDs from `dadamachines/ctag-tbd`.
pub fn available_plugin_ids() -> Vec<String> {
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

pub struct CtagEngine {
    raw: *mut CtagEngineHandle,
    external_module: Option<ExternalDspModule>,
    sdcard_root: Option<PathBuf>,
    srom_path: Option<PathBuf>,
    host_sample_rate: f32,
    // Fixed 32-frame native accumulation & resampling state
    in_fifo: Vec<[f32; 2]>,
    out_fifo: Vec<[f32; 2]>,
    out_fifo_pos: usize,
    resample_phase: f64,
    prev_out: [f32; 2],
    curr_out: [f32; 2],
    pending_midi: Vec<u8>,
}

unsafe impl Send for CtagEngine {}

impl Drop for CtagEngine {
    fn drop(&mut self) {
        if !self.raw.is_null() {
            unsafe { ctag_engine_destroy(self.raw) };
            self.raw = std::ptr::null_mut();
        }
    }
}

impl CtagEngine {
    pub fn new(sdcard_root: Option<&Path>, srom_path: Option<&Path>) -> Result<Self, String> {
        let (default_sd, default_rom) = discover_default_assets();
        let sd = sdcard_root.map(PathBuf::from).or(default_sd);
        let rom = srom_path.map(PathBuf::from).or(default_rom);

        let c_sd = sd
            .as_ref()
            .and_then(|p| CString::new(p.to_string_lossy().as_bytes()).ok());
        let c_rom = rom
            .as_ref()
            .and_then(|p| CString::new(p.to_string_lossy().as_bytes()).ok());

        let raw = unsafe {
            ctag_engine_create(
                c_sd.as_ref().map_or(std::ptr::null(), |s| s.as_ptr()),
                c_rom.as_ref().map_or(std::ptr::null(), |s| s.as_ptr()),
            )
        };
        if raw.is_null() {
            return Err("Failed to initialize native ctag-tbd DSP engine".to_string());
        }

        let mut engine = Self {
            raw,
            external_module: None,
            sdcard_root: sd,
            srom_path: rom,
            host_sample_rate: CTAG_NATIVE_SAMPLE_RATE,
            in_fifo: Vec::with_capacity(256),
            out_fifo: Vec::with_capacity(256),
            out_fifo_pos: 0,
            resample_phase: 0.0,
            prev_out: [0.0, 0.0],
            curr_out: [0.0, 0.0],
            pending_midi: Vec::with_capacity(4096),
        };
        // Default TBD-16 firmware is GrooveBoxRack
        let _ = engine.load_plugin("GrooveBoxRack");
        Ok(engine)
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

    pub fn set_sdcard_root(&mut self, path: &Path) -> Result<(), String> {
        let c = CString::new(path.to_string_lossy().as_bytes())
            .map_err(|_| "Invalid sdcard path".to_string())?;
        unsafe { ctag_set_sdcard_root(c.as_ptr()) };
        self.sdcard_root = Some(path.to_path_buf());
        Ok(())
    }

    pub fn load_sample_rom(&mut self, path: &Path) -> Result<(), String> {
        if !path.exists() {
            return Err(format!("Sample ROM not found: {}", path.display()));
        }
        let c = CString::new(path.to_string_lossy().as_bytes())
            .map_err(|_| "Invalid sample ROM path".to_string())?;
        let rc = unsafe { ctag_load_sample_rom(c.as_ptr()) };
        if rc != 0 {
            return Err(format!("Failed to load sample ROM (code {rc})"));
        }
        self.srom_path = Some(path.to_path_buf());
        // Reload active plugin so ctagSampleRom refreshes headers from newly loaded flash image
        let active = self.active_plugin_id();
        if !active.is_empty() {
            let _ = self.load_plugin(&active);
        }
        Ok(())
    }

    pub fn refresh_sample_rom(&mut self) {
        unsafe {
            ctag_refresh_sample_rom();
        }
    }

    pub fn set_active_sample_kit(&mut self, kit_index: i32) -> Result<(), String> {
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
        let c_path = CString::new(wav_path.to_string_lossy().as_bytes())
            .map_err(|_| "Invalid WAV path".to_string())?;
        let c_name = CString::new(display_name).map_err(|_| "Invalid sample name".to_string())?;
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
        unsafe { ctag_get_sample_rom_slice_count() }
    }

    pub fn sample_kits_json(&self) -> String {
        let ptr = unsafe { ctag_get_sample_kits_json() };
        if ptr.is_null() {
            return "{}".to_string();
        }
        unsafe { CStr::from_ptr(ptr) }
            .to_string_lossy()
            .into_owned()
    }

    pub fn load_plugin(&mut self, plugin_id: &str) -> Result<(), String> {
        self.external_module = None;
        let c = CString::new(plugin_id).map_err(|_| "Invalid plugin id".to_string())?;
        let rc = unsafe { ctag_engine_load_plugin(self.raw, c.as_ptr()) };
        if rc != 0 {
            return Err(format!("Failed to load CTAG plugin '{plugin_id}' (code {rc})"));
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
        let ptr = unsafe { ctag_engine_get_active_plugin_id(self.raw) };
        if ptr.is_null() {
            return String::new();
        }
        unsafe { CStr::from_ptr(ptr) }
            .to_string_lossy()
            .into_owned()
    }

    pub fn is_groovebox(&self) -> bool {
        self.external_module.is_none() && unsafe { ctag_engine_is_groovebox(self.raw) } != 0
    }

    pub fn get_params_json(&self) -> String {
        let ptr = unsafe { ctag_engine_get_params_json(self.raw) };
        if ptr.is_null() {
            return "{}".to_string();
        }
        unsafe { CStr::from_ptr(ptr) }
            .to_string_lossy()
            .into_owned()
    }

    pub fn get_param_specs(&self) -> Vec<CtagParamSpec> {
        let json = self.get_params_json();
        let Ok(val) = serde_json::from_str::<serde_json::Value>(&json) else {
            return Vec::new();
        };
        let Some(params) = val.get("params").and_then(|v| v.as_array()) else {
            return Vec::new();
        };
        params
            .iter()
            .filter_map(|item| {
                let id = item.get("id")?.as_str()?.to_string();
                let name = item
                    .get("name")
                    .and_then(|v| v.as_str())
                    .unwrap_or(&id)
                    .to_string();
                let min = item.get("min").and_then(|v| v.as_i64()).unwrap_or(0) as i32;
                let max = item.get("max").and_then(|v| v.as_i64()).unwrap_or(4095) as i32;
                let current = item.get("current").and_then(|v| v.as_i64()).unwrap_or(0) as i32;
                let hint = item
                    .get("hint")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                Some(CtagParamSpec {
                    id,
                    name,
                    min,
                    max,
                    current,
                    hint,
                })
            })
            .collect()
    }

    pub fn get_presets_json(&self) -> String {
        let ptr = unsafe { ctag_engine_get_presets_json(self.raw) };
        if ptr.is_null() {
            return "[]".to_string();
        }
        unsafe { CStr::from_ptr(ptr) }
            .to_string_lossy()
            .into_owned()
    }

    pub fn set_param(&mut self, param_id: &str, value: i32) -> Result<(), String> {
        let c = CString::new(param_id).map_err(|_| "Invalid param id".to_string())?;
        let rc = unsafe { ctag_engine_set_param(self.raw, c.as_ptr(), value) };
        if rc != 0 {
            return Err(format!("set_param('{param_id}') failed ({rc})"));
        }
        Ok(())
    }

    pub fn load_preset(&mut self, preset_num: i32) -> Result<(), String> {
        let rc = unsafe { ctag_engine_load_preset(self.raw, preset_num) };
        if rc != 0 {
            return Err(format!("load_preset({preset_num}) failed ({rc})"));
        }
        Ok(())
    }

    pub fn apply_params_json(&mut self, json: &str) -> Result<(), String> {
        let c = CString::new(json).map_err(|_| "Invalid JSON string".to_string())?;
        let rc = unsafe { ctag_engine_apply_params_json(self.raw, c.as_ptr()) };
        if rc != 0 {
            return Err(format!("apply_params_json failed ({rc})"));
        }
        Ok(())
    }

    pub fn set_track_machine(&mut self, track: u8, machine_id: &str, vol_mult: f32) -> Result<(), String> {
        let c = CString::new(machine_id).map_err(|_| "Invalid machine id".to_string())?;
        let rc = unsafe { ctag_engine_set_track_machine(self.raw, track, c.as_ptr(), vol_mult) };
        if rc != 0 {
            return Err(format!("set_track_machine({track}, '{machine_id}') failed ({rc})"));
        }
        Ok(())
    }

    pub fn set_track_mute(&mut self, track: u8, muted: bool) -> Result<(), String> {
        let rc = unsafe { ctag_engine_set_track_mute(self.raw, track, u8::from(muted)) };
        if rc != 0 {
            return Err(format!("set_track_mute({track}) failed ({rc})"));
        }
        Ok(())
    }

    pub fn set_track_bank(&mut self, track: u8, bank: u16) -> Result<(), String> {
        let rc = unsafe { ctag_engine_set_track_bank(self.raw, track, bank) };
        if rc != 0 {
            return Err(format!("set_track_bank({track}) failed ({rc})"));
        }
        Ok(())
    }

    pub fn queue_midi(&mut self, bytes: &[u8]) {
        const MAX_PENDING_MIDI: usize = 8192;
        if self.pending_midi.len() + bytes.len() <= MAX_PENDING_MIDI {
            self.pending_midi.extend_from_slice(bytes);
        }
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
            ext.process_block32(buf, cv, trig, midi, tempo_x100);
            return;
        }
        unsafe {
            ctag_engine_process_block32(
                self.raw,
                buf.as_mut_ptr(),
                cv.as_ptr(),
                trig.as_ptr(),
                if midi.is_empty() { std::ptr::null() } else { midi.as_ptr() },
                midi.len() as u32,
                tempo_x100,
                quantum,
            );
        }
    }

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
                let s = if i < self.in_fifo.len() {
                    self.in_fifo[i]
                } else {
                    in_sample
                };
                block[i * 2] = s[0];
                block[i * 2 + 1] = s[1];
            }
            self.in_fifo.clear();

            let mut midi_copy = [0u8; 384];
            let mut midi_len = 0usize;
            if !self.pending_midi.is_empty() {
                // Drain up to 384 bytes (a multiple of 3 so 3-byte MIDI messages never split)
                // cleanly across consecutive 32-frame blocks without overflowing CTAG's 400B buffer.
                let mut take = self.pending_midi.len().min(384);
                if take < self.pending_midi.len() {
                    // Avoid splitting a multi-byte MIDI message at the chunk boundary
                    while take > 0 && (self.pending_midi[take] & 0x80) == 0 {
                        take -= 1;
                    }
                    if take == 0 {
                        take = self.pending_midi.len().min(384);
                    }
                }
                midi_copy[..take].copy_from_slice(&self.pending_midi[..take]);
                self.pending_midi.drain(..take);
                midi_len = take;
            }
            self.process_block32(&mut block, cv, trig, &midi_copy[..midi_len], tempo_bpm, quantum);

            for i in 0..CTAG_BLOCK_FRAMES {
                self.out_fifo.push([block[i * 2], block[i * 2 + 1]]);
            }
        }
        let out = self.out_fifo[self.out_fifo_pos];
        self.out_fifo_pos += 1;
        out
    }

    /// Processes an arbitrary-length stereo DAW buffer at `host_sample_rate`.
    /// When `host_sample_rate == 44100`, runs zero-overhead native 32-frame blocks.
    /// Otherwise transparently linear-resamples from 44.1 kHz to the host sample rate.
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
        assert!(ids.iter().any(|s| s == "GrooveBoxRack"), "GrooveBoxRack missing!");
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
        assert!(peak_l > 0.05 && peak_r > 0.05, "expected audible output, got L={peak_l} R={peak_r}");
    }

    #[test]
    fn can_hot_switch_to_standalone_ctag_plugin() {
        let mut eng = CtagEngine::new(None, None).expect("engine create");
        let ids = available_plugin_ids();
        let target = ids
            .iter()
            .find(|id| id.as_str() == "Braids" || id.as_str() == "Plaits" || id.as_str() == "MIPlaits")
            .cloned()
            .unwrap_or_else(|| ids.iter().find(|id| id.as_str() != "GrooveBoxRack").unwrap().clone());

        eng.load_plugin(&target).expect("load plugin");
        assert_eq!(eng.active_plugin_id(), target);
        let specs = eng.get_param_specs();
        assert!(!specs.is_empty(), "expected parameter specs for {target}");
    }
}
