#pragma once

#include <stdint.h>
#include <stddef.h>

#ifdef __cplusplus
extern "C" {
#endif

typedef struct CtagEngineHandle CtagEngineHandle;

// Global asset / sample-rom / live WAV sample loading
void ctag_set_sdcard_root(const char *path);
int  ctag_load_sample_rom(const char *srom_path);
int  ctag_refresh_sample_rom(void);
int  ctag_set_active_sample_kit(int32_t kit_index);
int  ctag_register_user_wav(uint32_t sample_slot, const char *wav_path, uint32_t nsamples, uint32_t data_offset, const char *display_name);
uint32_t ctag_get_sample_rom_slice_count(void);
const char *ctag_get_sample_kits_json(void);
const char *ctag_get_module_path(void);
size_t ctag_get_plugin_count(void);
const char *ctag_get_plugin_id(size_t index);

// Per-instance DSP engine lifecycle
CtagEngineHandle *ctag_engine_create(const char *sdcard_root, const char *srom_path);
void ctag_engine_destroy(CtagEngineHandle *h);

// Load any registered CTAG sound processor ("GrooveBoxRack" or any of the 57 CTAG plugins)
int ctag_engine_load_plugin(CtagEngineHandle *h, const char *plugin_id);
const char *ctag_engine_get_active_plugin_id(CtagEngineHandle *h);
int ctag_engine_is_groovebox(CtagEngineHandle *h);

// Parameter & preset inspection / control (returns pointer valid until next call on same handle)
const char *ctag_engine_get_params_json(CtagEngineHandle *h);
const char *ctag_engine_get_presets_json(CtagEngineHandle *h);
int ctag_engine_set_param(CtagEngineHandle *h, const char *param_id, int32_t value);
int ctag_engine_load_preset(CtagEngineHandle *h, int32_t preset_num);
int ctag_engine_apply_params_json(CtagEngineHandle *h, const char *json_str);

// GrooveBoxRack-specific helpers (safe no-op if active plugin != GrooveBoxRack)
int ctag_engine_set_track_machine(CtagEngineHandle *h, uint8_t track_idx, const char *machine_id, float vol_mult);
int ctag_engine_set_track_mute(CtagEngineHandle *h, uint8_t track_idx, uint8_t muted);
int ctag_engine_set_track_bank(CtagEngineHandle *h, uint8_t track_idx, uint16_t bank_idx);

// Audio + MIDI + CV processing for one 32-frame stereo interleaved block (64 floats)
// buf_interleaved_32x2: in-place stereo float32 buffer of length 64 (32 L/R pairs)
// cv4: optional 4 floats in [-1, 1] (may be NULL)
// trig2: optional 2 bytes (0 or 1, may be NULL)
// midi_bytes: optional raw MIDI stream for this block (may be NULL)
// tempo_bpm_x100: tempo * 100 (e.g. 12000 for 120.00 BPM)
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
