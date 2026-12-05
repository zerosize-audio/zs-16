#include "ctag_ffi.h"

#include <algorithm>
#include <cmath>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <memory>
#include <mutex>
#include <string>
#if defined(__APPLE__) || defined(__linux__)
#include <dlfcn.h>
#endif

#include "ctagSoundProcessor.hpp"
#include "ctagSoundProcessorFactory.hpp"
#include "ctagSoundProcessorGrooveBoxRack.hpp"
#include "ctagPluginIds.hpp"
#include "ctagSPAllocator.hpp"
#include "helpers/ctagSampleRom.hpp"

extern "C" {
#include "esp_spi_flash.h"
void ctag_vst_bind_arena(void *arena, std::size_t size);
void ctag_vst_set_active_sample_bank(int bank_index);
void ctag_vst_register_user_wav(uint32_t sample_slot, const char *full_path, uint32_t nsamples, uint32_t data_offset, const char *display_name);
}

using namespace CTAG::SP;

// Required global defined by CTAG simulator / sound processors
namespace CTAG {
    namespace RESOURCES {
        std::string sdcardRoot{"vendor/ctag-tbd/sdcard_image"};
    }
}

static std::mutex g_global_init_mutex;
static constexpr std::size_t kArenaSize = CONFIG_SP_FIXED_MEM_ALLOC_SZ;

struct CtagEngineHandle {
    void *arena = nullptr;
    ctagSoundProcessor *sp = nullptr;
    bool is_groovebox = false;
    std::string active_id;
    std::string cached_params_json;
    std::string cached_presets_json;
    std::mutex proc_mutex;

    CtagEngineHandle() {
        if (posix_memalign(&arena, 32, kArenaSize) != 0) {
            arena = nullptr;
        } else {
            std::memset(arena, 0, kArenaSize);
        }
    }

    ~CtagEngineHandle() {
        {
            std::lock_guard<std::mutex> glk(g_global_init_mutex);
            unload();
        }
        if (arena) {
            std::free(arena);
            arena = nullptr;
        }
    }

    void unload() {
        if (sp != nullptr) {
            // Explicitly invoke destructor without freeing arena memory
            sp->~ctagSoundProcessor();
            sp = nullptr;
        }
        is_groovebox = false;
        active_id.clear();
        if (arena) {
            std::memset(arena, 0, kArenaSize);
        }
    }
};

extern "C" {

void ctag_set_sdcard_root(const char *path) {
    if (!path) return;
    std::lock_guard<std::mutex> lk(g_global_init_mutex);
    CTAG::RESOURCES::sdcardRoot = path;
}

static std::string g_loaded_srom_path;
static std::unique_ptr<CTAG::SP::HELPERS::ctagSampleRom> g_keepalive_rom;

int ctag_load_sample_rom(const char *srom_path) {
    if (!srom_path) return -1;
    std::lock_guard<std::mutex> lk(g_global_init_mutex);
    if (g_loaded_srom_path != srom_path) {
        spi_flash_emu_release();
        spi_flash_emu_init(srom_path);
        g_loaded_srom_path = srom_path;
    }
    return 0;
}

int ctag_refresh_sample_rom(void) {
    std::lock_guard<std::mutex> lk(g_global_init_mutex);
    CTAG::SP::HELPERS::ctagSampleRom::RefreshDataStructure();
    return 0;
}

int ctag_set_active_sample_kit(int32_t kit_index) {
    std::lock_guard<std::mutex> lk(g_global_init_mutex);
    ctag_vst_set_active_sample_bank(kit_index);
    CTAG::SP::HELPERS::ctagSampleRom::RefreshDataStructure();
    return 0;
}

int ctag_register_user_wav(uint32_t sample_slot, const char *wav_path, uint32_t nsamples, uint32_t data_offset, const char *display_name) {
    std::lock_guard<std::mutex> lk(g_global_init_mutex);
    ctag_vst_register_user_wav(sample_slot, wav_path, nsamples, data_offset, display_name);
    CTAG::SP::HELPERS::ctagSampleRom::RefreshDataStructure();
    return 0;
}

uint32_t ctag_get_sample_rom_slice_count(void) {
    std::lock_guard<std::mutex> lk(g_global_init_mutex);
    if (g_keepalive_rom) {
        return g_keepalive_rom->GetNumberSlices();
    }
    return CTAG::SP::HELPERS::ctagSampleRom::GetNumberSlices2();
}

const char *ctag_get_sample_kits_json(void) {
    std::lock_guard<std::mutex> lk(g_global_init_mutex);
    static std::string cached_kits;
    cached_kits = CTAG::SP::HELPERS::ctagSampleRom::GetKitIndexJSON();
    return cached_kits.c_str();
}

const char *ctag_get_module_path(void) {
#if defined(__APPLE__) || defined(__linux__)
    std::lock_guard<std::mutex> lk(g_global_init_mutex);
    static std::string cached_path;
    if (cached_path.empty()) {
        Dl_info info{};
        if (dladdr(reinterpret_cast<const void *>(&ctag_get_module_path), &info) != 0 && info.dli_fname) {
            cached_path = info.dli_fname;
        }
    }
    return cached_path.c_str();
#else
    return "";
#endif
}

size_t ctag_get_plugin_count(void) {
    size_t n = 0;
    while (kCtagPluginIds[n] != nullptr) n++;
    return n;
}

const char *ctag_get_plugin_id(size_t index) {
    size_t n = ctag_get_plugin_count();
    if (index >= n) return nullptr;
    return kCtagPluginIds[index];
}

CtagEngineHandle *ctag_engine_create(const char *sdcard_root, const char *srom_path) {
    {
        std::lock_guard<std::mutex> lk(g_global_init_mutex);
        if (sdcard_root && sdcard_root[0] != '\0') {
            bool root_changed = (CTAG::RESOURCES::sdcardRoot != sdcard_root);
            CTAG::RESOURCES::sdcardRoot = sdcard_root;
            if (!g_keepalive_rom) {
                g_keepalive_rom = std::make_unique<CTAG::SP::HELPERS::ctagSampleRom>();
            } else if (root_changed || g_keepalive_rom->GetNumberSlices() == 0) {
                CTAG::SP::HELPERS::ctagSampleRom::RefreshDataStructure();
            }
        }
        if (srom_path && srom_path[0] != '\0' && g_loaded_srom_path.empty()) {
            spi_flash_emu_init(srom_path);
            g_loaded_srom_path = srom_path;
        }
    }
    return new CtagEngineHandle();
}

void ctag_engine_destroy(CtagEngineHandle *h) {
    delete h;
}

int ctag_engine_load_plugin(CtagEngineHandle *h, const char *plugin_id) {
    if (!h || !plugin_id || !h->arena) return -1;
    std::lock_guard<std::mutex> lk(h->proc_mutex);
    std::lock_guard<std::mutex> glk(g_global_init_mutex);

    h->unload();
    ctag_vst_bind_arena(h->arena, kArenaSize);
    ctagSoundProcessor *created = ctagSoundProcessorFactory::Create(
        std::string(plugin_id),
        ctagSPAllocator::AllocationType::STEREO
    );
    ctag_vst_bind_arena(nullptr, 0);

    if (!created) {
        return -2;
    }

    created->LoadPreset(0);
    h->sp = created;
    h->active_id = plugin_id;
    h->is_groovebox = (std::strcmp(plugin_id, "GrooveBoxRack") == 0);

    // Silence any voice whose Init() starts with an active envelope (e.g. FmKick::Init sets amp_env=1.0
    // with amp_decay_const uninitialized until first Trigger). Trigger once with zero decay & flush
    // silently so GrooveBoxRack starts at exact digital zero (0.0) when stopped.
    if (h->is_groovebox) {
        auto *rack = static_cast<ctagSoundProcessorGrooveBoxRack *>(created);
        rack->setTrackMute(15, true); // Track 16 (Audio Input) muted by default
        created->SetParamValue("ch16_lev", "current", 0);
        // Prime ch2 FmKick decay so amp_env decays to 0 cleanly during silent warmup
        created->SetParamValue("ch2_fmb1_d_b", "current", 0);
        created->SetParamValue("ch2_fmb1_d_m", "current", 0);
        created->SetParamValue("ch2_fmb1_d_f", "current", 0);
        float tmp_buf[64];
        float cv[4] = {0.f, 0.f, 0.f, 0.f};
        uint8_t trig[2] = {0, 0};
        uint8_t prime_note[3] = {0x99, 37, 1}; // ch9 note 37 = track 1 fmb trigger with d_b=0
        ProcessData pd{};
        pd.buf = tmp_buf;
        pd.cv = cv;
        pd.trig = trig;
        pd.sequencer_tempo = 12000;
        pd.sequencer_quantum = 4;
        std::memset(tmp_buf, 0, sizeof(tmp_buf));
        std::memcpy(pd.midi_bytes, prime_note, 3);
        pd.midi_bytes_length = 3;
        created->Process(pd);
        pd.midi_bytes_length = 0;
        for (int i = 0; i < 16; i++) {
            std::memset(tmp_buf, 0, sizeof(tmp_buf));
            created->Process(pd);
        }
        // Reload preset defaults for ch2 decay after amp_env is zeroed
        created->SetParamValue("ch2_fmb1_d_b", "current", 2048);
        // Zero reverb/delay tails accumulated during silent prime
        created->LoadPreset(0);
        for (int i = 0; i < 4; i++) {
            std::memset(tmp_buf, 0, sizeof(tmp_buf));
            created->Process(pd);
        }
    }
    return 0;
}

const char *ctag_engine_get_active_plugin_id(CtagEngineHandle *h) {
    if (!h) return "";
    return h->active_id.c_str();
}

int ctag_engine_is_groovebox(CtagEngineHandle *h) {
    if (!h) return 0;
    return h->is_groovebox ? 1 : 0;
}

const char *ctag_engine_get_params_json(CtagEngineHandle *h) {
    if (!h) return "{}";
    std::lock_guard<std::mutex> lk(h->proc_mutex);
    if (!h->sp) return "{}";
    const char *s = h->sp->GetCStrJSONParamSpecs();
    h->cached_params_json = s ? s : "{}";
    return h->cached_params_json.c_str();
}

const char *ctag_engine_get_presets_json(CtagEngineHandle *h) {
    if (!h) return "[]";
    std::lock_guard<std::mutex> lk(h->proc_mutex);
    if (!h->sp) return "[]";
    const char *s = h->sp->GetCStrJSONPresets();
    h->cached_presets_json = s ? s : "[]";
    return h->cached_presets_json.c_str();
}

int ctag_engine_set_param(CtagEngineHandle *h, const char *param_id, int32_t value) {
    if (!h || !param_id) return -1;
    std::lock_guard<std::mutex> lk(h->proc_mutex);
    if (!h->sp) return -2;
    h->sp->SetParamValue(std::string(param_id), std::string("current"), static_cast<int>(value));
    return 0;
}

int ctag_engine_load_preset(CtagEngineHandle *h, int32_t preset_num) {
    if (!h) return -1;
    std::lock_guard<std::mutex> lk(h->proc_mutex);
    if (!h->sp) return -2;
    h->sp->LoadPreset(static_cast<int>(preset_num));
    return 0;
}

int ctag_engine_apply_params_json(CtagEngineHandle *h, const char *json_str) {
    if (!h || !json_str) return -1;
    std::lock_guard<std::mutex> lk(h->proc_mutex);
    if (!h->sp) return -2;
    h->sp->SetChannelParamsFromCStrJSON(std::string(json_str));
    return 0;
}

int ctag_engine_set_track_machine(CtagEngineHandle *h, uint8_t track_idx, const char *machine_id, float vol_mult) {
    if (!h || !machine_id) return -1;
    std::lock_guard<std::mutex> lk(h->proc_mutex);
    if (!h->sp || !h->is_groovebox) return -2;
    auto *rack = static_cast<ctagSoundProcessorGrooveBoxRack *>(h->sp);
    // synthdefinitions.json calls Track 16's input machine "inp", while GrooveBoxRack registers "in"
    const char *mapped = (track_idx == 15 && std::strcmp(machine_id, "inp") == 0) ? "in" : machine_id;
    rack->setTrackMachine(track_idx, std::string(mapped), vol_mult);
    return 0;
}

int ctag_engine_set_track_mute(CtagEngineHandle *h, uint8_t track_idx, uint8_t muted) {
    if (!h) return -1;
    std::lock_guard<std::mutex> lk(h->proc_mutex);
    if (!h->sp || !h->is_groovebox) return -2;
    auto *rack = static_cast<ctagSoundProcessorGrooveBoxRack *>(h->sp);
    rack->setTrackMute(track_idx, muted != 0);
    return 0;
}

int ctag_engine_set_track_bank(CtagEngineHandle *h, uint8_t track_idx, uint16_t bank_idx) {
    if (!h) return -1;
    std::lock_guard<std::mutex> lk(h->proc_mutex);
    if (!h->sp || !h->is_groovebox) return -2;
    auto *rack = static_cast<ctagSoundProcessorGrooveBoxRack *>(h->sp);
    rack->setTrackBank(track_idx, bank_idx);
    return 0;
}

void ctag_engine_process_block32(
    CtagEngineHandle *h,
    float *buf_interleaved_32x2,
    const float *cv4,
    const uint8_t *trig2,
    const uint8_t *midi_bytes,
    uint32_t midi_len,
    uint32_t tempo_bpm_x100,
    uint8_t quantum
) {
    if (!h || !buf_interleaved_32x2) return;
    if (!h->proc_mutex.try_lock()) {
        // Never block the real-time audio thread while switching plugins
        std::memset(buf_interleaved_32x2, 0, 32 * 2 * sizeof(float));
        return;
    }

    if (!h->sp) {
        std::memset(buf_interleaved_32x2, 0, 32 * 2 * sizeof(float));
        h->proc_mutex.unlock();
        return;
    }

    float cv_local[4] = {0.f, 0.f, 0.f, 0.f};
    uint8_t trig_local[2] = {0, 0};
    if (cv4) std::memcpy(cv_local, cv4, sizeof(cv_local));
    if (trig2) std::memcpy(trig_local, trig2, sizeof(trig_local));

    ProcessData pd{};
    pd.buf = buf_interleaved_32x2;
    pd.controlData = nullptr;
    pd.cv = cv_local;
    pd.trig = trig_local;
    pd.sequencer_tempo = tempo_bpm_x100 > 0 ? tempo_bpm_x100 : 12000;
    pd.sequencer_quantum = quantum > 0 ? quantum : 4;

    if (midi_bytes && midi_len > 0) {
        uint32_t n = std::min<uint32_t>(midi_len, static_cast<uint32_t>(sizeof(pd.midi_bytes)));
        std::memcpy(pd.midi_bytes, midi_bytes, n);
        pd.midi_bytes_length = n;
    } else {
        pd.midi_bytes_length = 0;
    }

    h->sp->Process(pd);

    // Gentle safety soft-clip + NaN/Inf guard so DAW buses stay clean
    for (int i = 0; i < 64; i++) {
        float x = buf_interleaved_32x2[i];
        if (!(x == x) || x > 1e6f || x < -1e6f) {
            x = 0.f;
        } else if (x > 1.5f || x < -1.5f) {
            x = tanhf(x);
        }
        buf_interleaved_32x2[i] = x;
    }

    h->proc_mutex.unlock();
}

} // extern "C"
