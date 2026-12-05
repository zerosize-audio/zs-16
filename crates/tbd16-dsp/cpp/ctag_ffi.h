#pragma once

// C ABI between the Rust crate tbd16-dsp and the upstream ctag-tbd C++ DSP engine.
//
// Error handling: no C++ exception ever crosses this boundary. int-returning functions return 0
// on success and a negative CTAG_ERR_* code on failure; pointer-returning functions return
// nullptr or a valid fallback string; void functions do nothing (process: output silence).
//
// String lifetime: unless stated otherwise, a returned `const char *` points into a thread-local
// buffer owned by the library and stays valid until the next call of the SAME function on the
// SAME thread. Copy it before calling again. Never free it.
//
// Threading model
// ---------------
// Process-global state (shared by every engine instance in the process): CTAG::RESOURCES::
// sdcardRoot, the sample-ROM slice tables of ctagSampleRom (sample data buffer, slice
// offsets/sizes), the kit/user-WAV overrides and the emulated SPI flash. It is guarded by one
// process-wide reader/writer lock:
//   * [GLOBAL-W] functions take it exclusively (blocking). While one runs, EVERY instance's
//     ctag_engine_process_block32 outputs silent blocks (it never waits). They may do file I/O
//     (kit loading) while holding it. Call them from a non-realtime thread.
//   * [GLOBAL-R] functions take it shared (blocking). Non-realtime thread.
//
// Per-instance state (one CtagEngineHandle): the loaded sound processor and its parameter model.
//   * [RT] ctag_engine_process_block32: realtime-safe, never blocks; outputs a silent block if the
//     instance is being reconfigured ([INST-X]) or a [GLOBAL-W] call is in progress.
//   * [INST-Q] cheap: queues the change; it is applied at the start of the next process call
//     (or by the next [INST-R]/[INST-X] call), never silences audio.
//   * [INST-R] non-realtime; reads the parameter model without stopping audio (it briefly stops
//     audio only if queued [INST-Q] changes have not been applied yet and must be flushed first).
//   * [INST-X] non-realtime; reconfigures the processor and may cause silent blocks while it runs.
//   * Any per-instance function may be called from any thread, concurrently with others on the
//     same handle, EXCEPT ctag_engine_destroy, which must not race with any other call on h.

#include <stdint.h>
#include <stddef.h>

#ifdef __cplusplus
extern "C" {
#endif

#define CTAG_OK 0
#define CTAG_ERR_ARG (-1)        /* null / invalid argument */
#define CTAG_ERR_STATE (-2)      /* no processor loaded, wrong processor type, plugin not found */
#define CTAG_ERR_NOT_FOUND (-3)  /* file not found */
#define CTAG_ERR_INVALID (-4)    /* malformed input (e.g. JSON) */
#define CTAG_ERR_EXCEPTION (-99) /* a C++ exception was caught at the ABI boundary */

typedef struct CtagEngineHandle CtagEngineHandle;

// ---- Global asset / sample-rom / live WAV sample state ----------------------------------------

// [GLOBAL-W] Sets the sdcard_image root and re-reads the sample kits from it. Already loaded
// processors keep the parameter/preset JSON of the old root until they are reloaded.
int ctag_set_sdcard_root(const char *path);
// [GLOBAL-W] Loads a sample-rom.tbd into the emulated SPI flash (file is read before locking).
int ctag_load_sample_rom(const char *srom_path);
// [GLOBAL-W] Re-reads kits/samples from the current sdcard root.
int ctag_refresh_sample_rom(void);
// [GLOBAL-W] Selects the active sample kit and loads its samples.
int ctag_set_active_sample_kit(int32_t kit_index);
// [GLOBAL-W] Overrides one sample slot with a WAV file (nsamples == 0 or empty path clears it).
int ctag_register_user_wav(uint32_t sample_slot, const char *wav_path, uint32_t nsamples, uint32_t data_offset, const char *display_name);
// [GLOBAL-R]
uint32_t ctag_get_sample_rom_slice_count(void);
// [GLOBAL-R] Thread-local string (see "String lifetime").
const char *ctag_get_sample_kits_json(void);
// Any thread. Path of the binary containing this library ("" if unknown). Process-lifetime string.
const char *ctag_get_module_path(void);
// Any thread. Number of compiled-in sound processors (generated at build time).
size_t ctag_get_plugin_count(void);
// Any thread. Static string, or nullptr if index is out of range.
const char *ctag_get_plugin_id(size_t index);

// ---- Per-instance DSP engine lifecycle -------------------------------------------------------

// [GLOBAL-W] Creates an engine. sdcard_root / srom_path may be NULL or "" (keep current global
// state). Returns NULL only if memory allocation failed.
CtagEngineHandle *ctag_engine_create(const char *sdcard_root, const char *srom_path);
// Must not race with any other call on h. NULL is ignored.
void ctag_engine_destroy(CtagEngineHandle *h);

// [INST-X] Loads any compiled-in sound processor ("GrooveBoxRack" or any id from
// ctag_get_plugin_id). Discards queued parameter changes. Audio is silent while it runs.
int ctag_engine_load_plugin(CtagEngineHandle *h, const char *plugin_id);
// [INST-R] Thread-local string; "" when nothing is loaded.
const char *ctag_engine_get_active_plugin_id(CtagEngineHandle *h);
// [INST-R]
int ctag_engine_is_groovebox(CtagEngineHandle *h);

// [INST-R] Thread-local strings (see "String lifetime").
const char *ctag_engine_get_params_json(CtagEngineHandle *h);
const char *ctag_engine_get_presets_json(CtagEngineHandle *h);
// [INST-Q] Sets the "current" value of one parameter.
int ctag_engine_set_param(CtagEngineHandle *h, const char *param_id, int32_t value);
// [INST-X]
int ctag_engine_load_preset(CtagEngineHandle *h, int32_t preset_num);
// [INST-Q] JSON of the form {"params":[{"id":"..","current":N,"cv":N,"trig":N}, ...]}; parsed on
// the calling thread. Returns CTAG_ERR_INVALID if it is not of that form.
int ctag_engine_apply_params_json(CtagEngineHandle *h, const char *json_str);

// [INST-X] GrooveBoxRack-specific helpers (CTAG_ERR_STATE if the active plugin != GrooveBoxRack)
int ctag_engine_set_track_machine(CtagEngineHandle *h, uint8_t track_idx, const char *machine_id, float vol_mult);
int ctag_engine_set_track_mute(CtagEngineHandle *h, uint8_t track_idx, uint8_t muted);
int ctag_engine_set_track_bank(CtagEngineHandle *h, uint8_t track_idx, uint16_t bank_idx);

// [RT] Audio + MIDI + CV processing for one 32-frame stereo interleaved block (64 floats)
// buf_interleaved_32x2: in-place stereo float32 buffer of length 64 (32 L/R pairs)
// cv4: optional 4 floats in [-1, 1] (may be NULL)
// trig2: optional 2 bytes (0 or 1, may be NULL)
// midi_bytes: optional raw MIDI stream for this block (may be NULL); at most 400 bytes are used
// tempo_bpm_x100: tempo * 100 (e.g. 12000 for 120.00 BPM)
// Output is NaN/Inf-guarded and soft-clipped above +-1.5.
void ctag_engine_process_block32(
    CtagEngineHandle *h,
    float *buf_interleaved_32x2,
    const float *cv4,
    const uint8_t *trig2,
    const uint8_t *midi_bytes,
    uint32_t midi_len,
    uint32_t tempo_bpm_x100,
    uint8_t quantum
);

#ifdef __cplusplus
}
#endif
