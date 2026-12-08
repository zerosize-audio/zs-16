// C ABI implementation over the upstream ctag-tbd sound processors. See ctag_ffi.h for the
// threading contract; the locking scheme that implements it is described below.
//
// Locks (always acquired in this order when more than one is held with blocking calls):
//   1. h->proc_mutex   per instance. Guards h->sp while it is (re)created/destroyed and while it
//                      runs Process(). The audio thread only ever try_locks it.
//   2. h->param_mutex  per instance. Guards the pending-parameter queue and the processor's data
//                      model (ctagSPDataModel). The audio thread only ever try_locks it; when
//                      that fails it simply applies queued parameters one block later.
//   3. g_create_mutex  process-wide. Serialises processor construction/destruction (upstream
//                      ctagSPAllocator::allocationType and factory code are process-global).
//   4. g_sample_mutex  process-wide reader/writer lock over all sample-ROM / kit / user-WAV /
//                      sdcardRoot / SPI-flash-emulation state. Mutators take it exclusively;
//                      processor creation, parameter application and the audio path take it
//                      shared (the audio path with try_lock_shared, emitting silence on failure).
//
// h->sp may be read while holding either proc_mutex or param_mutex: every writer holds both.
//
// Audit of the audio path: Process() of the compiled processors (GrooveBoxRack + rack machines,
// rompler/wavetable voices) only reads the ctagSampleRom static slice tables (numberSlices,
// sliceSizes, sliceOffsets, ptrSPIRAM, nSlicesBuffered). It never constructs a
// ctagSampleRomModel, never takes g_srom_model_mutex (ctag_sample_rom_model_vst.cpp), never
// touches std::filesystem and never calls spi_flash_read. Those tables are rewritten/freed only by
// ctagSampleRom::RefreshDataStructure() and by the destructor of the last ctagSampleRom; the
// former only runs under the exclusive g_sample_mutex, and the latter never runs because
// g_keepalive_rom keeps one consumer alive for the whole process.

#include "ctag_ffi.h"
#include "ctag_vst_internal.h"

#include <algorithm>
#include <atomic>
#include <cmath>
#include <cstdio>
#include <cstring>
#include <exception>
#include <fstream>
#include <iterator>
#include <memory>
#include <mutex>
#include <shared_mutex>
#include <string>
#include <utility>
#include <vector>

#if defined(_WIN32)
#ifndef NOMINMAX
#define NOMINMAX
#endif
#ifndef WIN32_LEAN_AND_MEAN
#define WIN32_LEAN_AND_MEAN
#endif
#include <windows.h>
#else
#include <dlfcn.h>
#endif

#include "ctagSoundProcessor.hpp"
#include "ctagSoundProcessorFactory.hpp"
#include "ctagSoundProcessorGrooveBoxRack.hpp"
#include "ctagPluginIds.hpp"
#include "ctagSPAllocator.hpp"
#include "helpers/ctagSampleRom.hpp"
#include "rapidjson/document.h"

#include "esp_spi_flash.h"

using namespace CTAG::SP;

// Required global defined by CTAG simulator / sound processors. Empty until the host supplies a
// root (ctag_engine_create / ctag_set_sdcard_root); a relative default would resolve against the
// DAW's working directory. Guarded by g_sample_mutex.
namespace CTAG {
    namespace RESOURCES {
        std::string sdcardRoot{};
    }
}

namespace {

constexpr std::size_t kArenaSize = CONFIG_SP_FIXED_MEM_ALLOC_SZ;
constexpr std::size_t kBlockFrames = 32;
constexpr std::size_t kBlockSamples = kBlockFrames * 2;
// Upper bound for queued-but-unapplied parameter changes before set_param flushes synchronously
// (only reached when nobody calls process for a long time).
constexpr std::size_t kMaxPendingParams = 4096;

std::mutex g_create_mutex;
std::shared_mutex g_sample_mutex;

// --- state guarded by g_sample_mutex ---
std::string g_loaded_srom_path;
// Keeps one ctagSampleRom consumer alive for the whole process. Without it, unloading the last
// processor that owns a ctagSampleRom frees the static slice tables / sample buffer, and the next
// one re-reads every kit file from disk inside load_plugin. It also serves the slice count.
std::unique_ptr<HELPERS::ctagSampleRom> g_keepalive_rom;
// Emulated SPI flash (replaces simulator/fake-idf/esp_spi_flash.c so the file can be read before
// the exclusive lock is taken).
std::unique_ptr<std::vector<char>> g_flash_image;

const std::string kKeyCurrent{"current"};
const std::string kKeyCv{"cv"};
const std::string kKeyTrig{"trig"};

std::atomic<bool> g_logged_process_exception{false};

void log_exception(const char *fn, const char *what) noexcept {
    std::fprintf(stderr, "[tbd16-dsp] %s: C++ exception: %s\n", fn, what ? what : "unknown");
}

// Exception barrier for every extern "C" entry point.
template <typename R, typename F>
R guarded(const char *fn, R on_error, F &&body) noexcept {
    try {
        return body();
    } catch (const std::exception &e) {
        log_exception(fn, e.what());
    } catch (...) {
        log_exception(fn, nullptr);
    }
    return on_error;
}

template <typename F>
void guarded_void(const char *fn, F &&body) noexcept {
    try {
        body();
    } catch (const std::exception &e) {
        log_exception(fn, e.what());
    } catch (...) {
        log_exception(fn, nullptr);
    }
}

std::unique_ptr<std::vector<char>> read_file(const std::string &path) {
    std::ifstream f(path, std::ios::binary);
    if (!f) return nullptr;
    f.seekg(0, std::ios::end);
    std::streamoff size = f.tellg();
    if (size <= 0) return nullptr;
    f.seekg(0, std::ios::beg);
    auto buf = std::make_unique<std::vector<char>>(static_cast<std::size_t>(size));
    f.read(buf->data(), size);
    buf->resize(static_cast<std::size_t>(f.gcount()));
    if (buf->empty()) return nullptr;
    return buf;
}

// Binds a per-instance arena to this thread for the duration of a factory Create() call.
class ArenaBinding {
public:
    ArenaBinding(void *arena, std::size_t size) { ctag_vst_bind_arena(arena, size); }
    ~ArenaBinding() {
        ctag_vst_bind_arena(nullptr, 0);
        // Only non-null if Create() failed after an oversized allocation (vendor delete is a no-op).
        ctag_vst::aligned_free_bytes(ctag_vst_take_overflow_alloc());
    }
    ArenaBinding(const ArenaBinding &) = delete;
    ArenaBinding &operator=(const ArenaBinding &) = delete;
    void *take_overflow() { return ctag_vst_take_overflow_alloc(); }
};

void silence(float *buf) {
    std::memset(buf, 0, kBlockSamples * sizeof(float));
}

} // namespace

// Status byte of the private 14-bit controller message (see ctag_engine_process_block32).
constexpr uint8_t kCc14Status = 0xF4;

struct PendingParam {
    std::string id;
    const std::string *key; // kKeyCurrent / kKeyCv / kKeyTrig
    int value;
};

struct CtagEngineHandle {
    void *arena = nullptr;

    // Writers hold proc_mutex AND param_mutex; readers hold either.
    ctagSoundProcessor *sp = nullptr;
    void *sp_overflow = nullptr; // heap block of an oversized processor object (see allocator)
    bool sp_is_groovebox = false;

    std::mutex proc_mutex;
    std::mutex param_mutex;
    // Guarded by param_mutex. Entries [0, pending_applied) were applied and are erased by the next
    // non-realtime caller, so the audio thread never frees memory.
    std::vector<PendingParam> pending;
    std::size_t pending_applied = 0;
    std::atomic<bool> loaded{false};

    // Copies for cheap, audio-independent getters.
    std::mutex meta_mutex;
    std::string active_id;
    bool meta_is_groovebox = false;

    CtagEngineHandle() {
        arena = ctag_vst::aligned_alloc_bytes(32, kArenaSize);
        if (arena) std::memset(arena, 0, kArenaSize);
        pending.reserve(256);
    }

    ~CtagEngineHandle() {
        {
            std::lock_guard<std::mutex> pl(proc_mutex);
            std::lock_guard<std::mutex> ql(param_mutex);
            std::lock_guard<std::mutex> cl(g_create_mutex);
            std::shared_lock<std::shared_mutex> sl(g_sample_mutex);
            unload();
        }
        ctag_vst::aligned_free_bytes(arena);
        arena = nullptr;
    }

    CtagEngineHandle(const CtagEngineHandle &) = delete;
    CtagEngineHandle &operator=(const CtagEngineHandle &) = delete;

    // Requires proc_mutex, param_mutex, g_create_mutex and shared g_sample_mutex.
    void unload() {
        if (sp != nullptr) {
            // Explicitly invoke destructor without freeing arena memory
            sp->~ctagSoundProcessor();
            sp = nullptr;
        }
        ctag_vst::aligned_free_bytes(sp_overflow);
        sp_overflow = nullptr;
        sp_is_groovebox = false;
        loaded.store(false);
        pending.clear();
        pending_applied = 0;
        {
            std::lock_guard<std::mutex> ml(meta_mutex);
            active_id.clear();
            meta_is_groovebox = false;
        }
        if (arena) {
            std::memset(arena, 0, kArenaSize);
        }
    }
};

namespace {

// Requires param_mutex, shared g_sample_mutex, and either proc_mutex or being the audio thread
// inside process (which holds proc_mutex). Applies queued parameter changes in order without
// allocating or freeing.
void apply_pending_locked(CtagEngineHandle *h) {
    if (h->sp == nullptr) {
        h->pending_applied = h->pending.size();
        return;
    }
    while (h->pending_applied < h->pending.size()) {
        // Advance first so a throwing entry is skipped rather than retried every block.
        const PendingParam &p = h->pending[h->pending_applied++];
        h->sp->SetParamValue(p.id, *p.key, p.value);
    }
}

// Requires param_mutex. Non-realtime only (destroys strings).
void compact_pending_locked(CtagEngineHandle *h) {
    if (h->pending_applied == 0) return;
    h->pending.erase(h->pending.begin(), h->pending.begin() + static_cast<std::ptrdiff_t>(h->pending_applied));
    h->pending_applied = 0;
}

// [INST-R] access to the data model: holds param_mutex; if queued changes are pending it also
// takes proc_mutex (+ shared sample lock) to flush them first so readers see their own writes.
class ModelReadLock {
public:
    explicit ModelReadLock(CtagEngineHandle *h)
        : proc_(h->proc_mutex, std::defer_lock), params_(h->param_mutex),
          samples_(g_sample_mutex, std::defer_lock) {
        if (h->pending_applied < h->pending.size()) {
            params_.unlock();
            proc_.lock();
            params_.lock();
            samples_.lock();
            apply_pending_locked(h);
        }
        compact_pending_locked(h);
    }

private:
    std::unique_lock<std::mutex> proc_;
    std::unique_lock<std::mutex> params_;
    std::shared_lock<std::shared_mutex> samples_;
};

// [INST-X] exclusive access to the processor; flushes queued parameter changes first.
class InstanceLock {
public:
    explicit InstanceLock(CtagEngineHandle *h)
        : proc_(h->proc_mutex), params_(h->param_mutex), samples_(g_sample_mutex) {
        apply_pending_locked(h);
        compact_pending_locked(h);
    }

private:
    std::lock_guard<std::mutex> proc_;
    std::lock_guard<std::mutex> params_;
    std::shared_lock<std::shared_mutex> samples_;
};

void flush_pending(CtagEngineHandle *h) {
    InstanceLock lk(h);
}

// Requires exclusive g_sample_mutex.
void refresh_sample_rom_locked() {
    HELPERS::ctagSampleRom::RefreshDataStructure();
}

} // namespace

// Emulated SPI flash read used by fake-idf esp_flash_read(). Callers must hold g_sample_mutex
// (shared); no compiled processor calls it at the time of writing. Out-of-range bytes read as 0.
extern "C" esp_err_t spi_flash_read(size_t src, void *dstv, size_t size) {
    auto *dst = static_cast<unsigned char *>(dstv);
    const std::vector<char> *img = g_flash_image.get();
    if (img == nullptr || src >= img->size()) {
        std::memset(dst, 0, size);
        return ESP_OK;
    }
    std::size_t avail = img->size() - src;
    std::size_t n = size < avail ? size : avail;
    std::memcpy(dst, img->data() + src, n);
    if (n < size) std::memset(dst + n, 0, size - n);
    return ESP_OK;
}

extern "C" {

int ctag_set_sdcard_root(const char *path) {
    if (!path) return CTAG_ERR_ARG;
    return guarded(__func__, CTAG_ERR_EXCEPTION, [&] {
        std::string root(path);
        std::unique_lock<std::shared_mutex> xl(g_sample_mutex);
        CTAG::RESOURCES::sdcardRoot = std::move(root);
        refresh_sample_rom_locked();
        return CTAG_OK;
    });
}

int ctag_load_sample_rom(const char *srom_path) {
    if (!srom_path) return CTAG_ERR_ARG;
    return guarded(__func__, CTAG_ERR_EXCEPTION, [&] {
        std::string path(srom_path);
        {
            std::shared_lock<std::shared_mutex> sl(g_sample_mutex);
            if (g_loaded_srom_path == path) return CTAG_OK;
        }
        // Read outside the lock; only the pointer swap happens while audio is held off.
        std::unique_ptr<std::vector<char>> image = read_file(path);
        if (!image) return CTAG_ERR_NOT_FOUND;
        {
            std::unique_lock<std::shared_mutex> xl(g_sample_mutex);
            std::swap(g_flash_image, image);
            g_loaded_srom_path = std::move(path);
        }
        return CTAG_OK; // previous image (now in `image`) is freed here, outside the lock
    });
}

int ctag_refresh_sample_rom(void) {
    return guarded(__func__, CTAG_ERR_EXCEPTION, [] {
        std::unique_lock<std::shared_mutex> xl(g_sample_mutex);
        refresh_sample_rom_locked();
        return CTAG_OK;
    });
}

int ctag_set_active_sample_kit(int32_t kit_index) {
    return guarded(__func__, CTAG_ERR_EXCEPTION, [&] {
        // The kit's WAV files are read by upstream RefreshDataStructure(), which must run under
        // the exclusive lock because it rewrites the tables the audio thread reads.
        std::unique_lock<std::shared_mutex> xl(g_sample_mutex);
        int rc = ctag_vst_set_active_sample_bank(kit_index);
        if (rc != CTAG_OK) return rc;
        refresh_sample_rom_locked();
        return CTAG_OK;
    });
}

int ctag_register_user_wav(uint32_t sample_slot, const char *wav_path, uint32_t nsamples, uint32_t data_offset, const char *display_name) {
    return guarded(__func__, CTAG_ERR_EXCEPTION, [&] {
        std::unique_lock<std::shared_mutex> xl(g_sample_mutex);
        int rc = ctag_vst_register_user_wav(sample_slot, wav_path, nsamples, data_offset, display_name);
        if (rc != CTAG_OK) return rc;
        refresh_sample_rom_locked();
        return CTAG_OK;
    });
}

uint32_t ctag_get_sample_rom_slice_count(void) {
    return guarded(__func__, uint32_t{0}, [] {
        std::shared_lock<std::shared_mutex> sl(g_sample_mutex);
        if (g_keepalive_rom) {
            return g_keepalive_rom->GetNumberSlices();
        }
        return HELPERS::ctagSampleRom::GetNumberSlices2();
    });
}

const char *ctag_get_sample_kits_json(void) {
    thread_local std::string tl_kits;
    return guarded<const char *>(__func__, "{}", [] {
        std::string json;
        {
            std::shared_lock<std::shared_mutex> sl(g_sample_mutex);
            json = HELPERS::ctagSampleRom::GetKitIndexJSON();
        }
        tl_kits = std::move(json);
        return tl_kits.c_str();
    });
}

const char *ctag_get_module_path(void) {
    return guarded<const char *>(__func__, "", [] {
        // Computed once (thread-safe static init), immutable afterwards.
        static const std::string cached_path = [] {
            std::string out;
#if defined(_WIN32)
            HMODULE module = nullptr;
            if (GetModuleHandleExW(GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
                                   reinterpret_cast<LPCWSTR>(&ctag_get_module_path), &module)) {
                std::wstring wide(32768, L'\0');
                DWORD n = GetModuleFileNameW(module, &wide[0], static_cast<DWORD>(wide.size()));
                if (n > 0 && n < wide.size()) {
                    int len = WideCharToMultiByte(CP_UTF8, 0, wide.c_str(), static_cast<int>(n), nullptr, 0, nullptr, nullptr);
                    if (len > 0) {
                        out.resize(static_cast<std::size_t>(len));
                        WideCharToMultiByte(CP_UTF8, 0, wide.c_str(), static_cast<int>(n), &out[0], len, nullptr, nullptr);
                    }
                }
            }
#else
            Dl_info info{};
            if (dladdr(reinterpret_cast<const void *>(&ctag_get_module_path), &info) != 0 && info.dli_fname) {
                out = info.dli_fname;
            }
#endif
            return out;
        }();
        return cached_path.c_str();
    });
}

// ctag_get_plugin_count / ctag_get_plugin_id / spi_flash_read only read static tables and use
// memcpy/memset: they cannot throw, so they need no exception barrier.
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
    return guarded<CtagEngineHandle *>(__func__, nullptr, [&]() -> CtagEngineHandle * {
        std::string sd = sdcard_root ? sdcard_root : "";
        std::string rom = srom_path ? srom_path : "";

        std::unique_ptr<std::vector<char>> rom_image;
        if (!rom.empty()) {
            bool need_rom;
            {
                std::shared_lock<std::shared_mutex> sl(g_sample_mutex);
                need_rom = g_loaded_srom_path.empty();
            }
            if (need_rom) rom_image = read_file(rom); // outside the exclusive lock
        }

        // Check under the shared lock first: the exclusive lock silences every other instance's
        // audio for a block, so take it only when the shared sample state has to change.
        bool shared_state_changes;
        {
            std::shared_lock<std::shared_mutex> sl(g_sample_mutex);
            shared_state_changes =
                !g_keepalive_rom || (!sd.empty() && CTAG::RESOURCES::sdcardRoot != sd) ||
                (g_keepalive_rom->GetNumberSlices() == 0 && !CTAG::RESOURCES::sdcardRoot.empty()) ||
                (rom_image && g_loaded_srom_path.empty());
        }
        if (shared_state_changes) {
            std::unique_lock<std::shared_mutex> xl(g_sample_mutex);
            bool root_changed = false;
            if (!sd.empty() && CTAG::RESOURCES::sdcardRoot != sd) {
                CTAG::RESOURCES::sdcardRoot = sd;
                root_changed = true;
            }
            if (!g_keepalive_rom) {
                // First consumer: the constructor runs RefreshDataStructure().
                g_keepalive_rom = std::make_unique<HELPERS::ctagSampleRom>();
            } else if (root_changed ||
                       (g_keepalive_rom->GetNumberSlices() == 0 && !CTAG::RESOURCES::sdcardRoot.empty())) {
                refresh_sample_rom_locked();
            }
            if (rom_image && g_loaded_srom_path.empty()) {
                g_flash_image = std::move(rom_image);
                g_loaded_srom_path = rom;
            }
        }

        auto h = std::make_unique<CtagEngineHandle>();
        if (h->arena == nullptr) return nullptr;
        return h.release();
    });
}

void ctag_engine_destroy(CtagEngineHandle *h) {
    guarded_void(__func__, [&] { delete h; });
}

int ctag_engine_load_plugin(CtagEngineHandle *h, const char *plugin_id) {
    if (!h || !plugin_id || !h->arena) return CTAG_ERR_ARG;
    return guarded(__func__, CTAG_ERR_EXCEPTION, [&] {
        std::string id(plugin_id);
        // Audio of this instance is silent while this runs (process try_locks proc_mutex).
        std::lock_guard<std::mutex> pl(h->proc_mutex);
        std::lock_guard<std::mutex> ql(h->param_mutex);
        std::lock_guard<std::mutex> cl(g_create_mutex);
        // Processor construction reads sdcardRoot (plugin JSON) and may read sample tables.
        std::shared_lock<std::shared_mutex> sl(g_sample_mutex);

        h->unload(); // also discards queued parameter changes of the previous processor

        ctagSoundProcessor *created = nullptr;
        {
            ArenaBinding binding(h->arena, kArenaSize);
            created = ctagSoundProcessorFactory::Create(id, ctagSPAllocator::AllocationType::STEREO);
            if (created) h->sp_overflow = binding.take_overflow();
        }
        if (!created) {
            return CTAG_ERR_STATE;
        }
        // Owned by the handle from here on, so a throw below still gets cleaned up by unload().
        h->sp = created;
        bool is_groovebox = (id == "GrooveBoxRack");
        h->sp_is_groovebox = is_groovebox;

        created->LoadPreset(0);

        // Silence any voice whose Init() starts with an active envelope (e.g. FmKick::Init sets amp_env=1.0
        // with amp_decay_const uninitialized until first Trigger). Trigger once with zero decay & flush
        // silently so GrooveBoxRack starts at exact digital zero (0.0) when stopped.
        if (is_groovebox) {
            auto *rack = static_cast<ctagSoundProcessorGrooveBoxRack *>(created);
            rack->setTrackMute(15, true); // Track 16 (Audio Input) muted by default
            created->SetParamValue("ch16_lev", "current", 0);
            // Prime ch2 FmKick decay so amp_env decays to 0 cleanly during silent warmup
            created->SetParamValue("ch2_fmb1_d_b", "current", 0);
            created->SetParamValue("ch2_fmb1_d_m", "current", 0);
            created->SetParamValue("ch2_fmb1_d_f", "current", 0);
            float tmp_buf[kBlockSamples];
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

        {
            std::lock_guard<std::mutex> ml(h->meta_mutex);
            h->active_id = id;
            h->meta_is_groovebox = is_groovebox;
        }
        h->loaded.store(true);
        return CTAG_OK;
    });
}

const char *ctag_engine_get_active_plugin_id(CtagEngineHandle *h) {
    if (!h) return "";
    thread_local std::string tl_id;
    return guarded<const char *>(__func__, "", [&] {
        std::lock_guard<std::mutex> ml(h->meta_mutex);
        tl_id = h->active_id;
        return tl_id.c_str();
    });
}

int ctag_engine_is_groovebox(CtagEngineHandle *h) {
    if (!h) return 0;
    return guarded(__func__, 0, [&] {
        std::lock_guard<std::mutex> ml(h->meta_mutex);
        return h->meta_is_groovebox ? 1 : 0;
    });
}

const char *ctag_engine_get_params_json(CtagEngineHandle *h) {
    if (!h) return "{}";
    thread_local std::string tl_params;
    return guarded<const char *>(__func__, "{}", [&] {
        ModelReadLock lk(h);
        if (!h->sp) return "{}";
        const char *s = h->sp->GetCStrJSONParamSpecs();
        tl_params = s ? s : "{}";
        return tl_params.c_str();
    });
}

const char *ctag_engine_get_presets_json(CtagEngineHandle *h) {
    if (!h) return "[]";
    thread_local std::string tl_presets;
    return guarded<const char *>(__func__, "[]", [&] {
        ModelReadLock lk(h);
        if (!h->sp) return "[]";
        const char *s = h->sp->GetCStrJSONPresets();
        tl_presets = s ? s : "[]";
        return tl_presets.c_str();
    });
}

int ctag_engine_set_param(CtagEngineHandle *h, const char *param_id, int32_t value) {
    if (!h || !param_id) return CTAG_ERR_ARG;
    return guarded(__func__, CTAG_ERR_EXCEPTION, [&] {
        if (!h->loaded.load()) return CTAG_ERR_STATE;
        PendingParam p{std::string(param_id), &kKeyCurrent, static_cast<int>(value)};
        bool must_flush;
        {
            std::lock_guard<std::mutex> ql(h->param_mutex);
            compact_pending_locked(h);
            h->pending.push_back(std::move(p));
            must_flush = h->pending.size() > kMaxPendingParams;
        }
        if (must_flush) flush_pending(h);
        return CTAG_OK;
    });
}

int ctag_engine_load_preset(CtagEngineHandle *h, int32_t preset_num) {
    if (!h) return CTAG_ERR_ARG;
    return guarded(__func__, CTAG_ERR_EXCEPTION, [&] {
        InstanceLock lk(h);
        if (!h->sp) return CTAG_ERR_STATE;
        h->sp->LoadPreset(static_cast<int>(preset_num));
        return CTAG_OK;
    });
}

int ctag_engine_apply_params_json(CtagEngineHandle *h, const char *json_str) {
    if (!h || !json_str) return CTAG_ERR_ARG;
    return guarded(__func__, CTAG_ERR_EXCEPTION, [&] {
        if (!h->loaded.load()) return CTAG_ERR_STATE;
        // Parse on the calling thread (same semantics as ctagSoundProcessor::
        // SetChannelParamsFromCStrJSON, minus its asserts on non-int values) and queue the result.
        rapidjson::Document d;
        d.Parse(json_str);
        if (d.HasParseError() || !d.IsObject() || !d.HasMember("params") || !d["params"].IsArray()) {
            return CTAG_ERR_INVALID;
        }
        std::vector<PendingParam> batch;
        for (const auto &v : d["params"].GetArray()) {
            if (!v.IsObject() || !v.HasMember("id") || !v["id"].IsString()) continue;
            std::string id = v["id"].GetString();
            const std::string *keys[3] = {&kKeyCurrent, &kKeyCv, &kKeyTrig};
            for (const std::string *key : keys) {
                auto it = v.FindMember(key->c_str());
                if (it != v.MemberEnd() && it->value.IsInt()) {
                    batch.push_back(PendingParam{id, key, it->value.GetInt()});
                }
            }
        }
        bool must_flush;
        {
            std::lock_guard<std::mutex> ql(h->param_mutex);
            compact_pending_locked(h);
            h->pending.insert(h->pending.end(), std::make_move_iterator(batch.begin()),
                              std::make_move_iterator(batch.end()));
            must_flush = h->pending.size() > kMaxPendingParams;
        }
        if (must_flush) flush_pending(h);
        return CTAG_OK;
    });
}

int ctag_engine_set_track_machine(CtagEngineHandle *h, uint8_t track_idx, const char *machine_id, float vol_mult) {
    if (!h || !machine_id) return CTAG_ERR_ARG;
    return guarded(__func__, CTAG_ERR_EXCEPTION, [&] {
        InstanceLock lk(h);
        if (!h->sp || !h->sp_is_groovebox) return CTAG_ERR_STATE;
        auto *rack = static_cast<ctagSoundProcessorGrooveBoxRack *>(h->sp);
        // synthdefinitions.json calls Track 16's input machine "inp", while GrooveBoxRack registers "in"
        const char *mapped = (track_idx == 15 && std::strcmp(machine_id, "inp") == 0) ? "in" : machine_id;
        rack->setTrackMachine(track_idx, std::string(mapped), vol_mult);
        return CTAG_OK;
    });
}

int ctag_engine_set_track_mute(CtagEngineHandle *h, uint8_t track_idx, uint8_t muted) {
    if (!h) return CTAG_ERR_ARG;
    return guarded(__func__, CTAG_ERR_EXCEPTION, [&] {
        InstanceLock lk(h);
        if (!h->sp || !h->sp_is_groovebox) return CTAG_ERR_STATE;
        auto *rack = static_cast<ctagSoundProcessorGrooveBoxRack *>(h->sp);
        rack->setTrackMute(track_idx, muted != 0);
        return CTAG_OK;
    });
}

int ctag_engine_set_track_bank(CtagEngineHandle *h, uint8_t track_idx, uint16_t bank_idx) {
    if (!h) return CTAG_ERR_ARG;
    return guarded(__func__, CTAG_ERR_EXCEPTION, [&] {
        InstanceLock lk(h);
        if (!h->sp || !h->sp_is_groovebox) return CTAG_ERR_STATE;
        auto *rack = static_cast<ctagSoundProcessorGrooveBoxRack *>(h->sp);
        rack->setTrackBank(track_idx, bank_idx);
        return CTAG_OK;
    });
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
    try {
        // Never block the real-time audio thread: any contention yields one silent block.
        std::unique_lock<std::mutex> pl(h->proc_mutex, std::try_to_lock);
        if (!pl.owns_lock() || h->sp == nullptr) {
            silence(buf_interleaved_32x2);
            return;
        }
        std::shared_lock<std::shared_mutex> sl(g_sample_mutex, std::try_to_lock);
        if (!sl.owns_lock()) {
            silence(buf_interleaved_32x2);
            return;
        }
        {
            // If a UI thread is queueing right now, its changes land in the next block instead.
            std::unique_lock<std::mutex> ql(h->param_mutex, std::try_to_lock);
            if (ql.owns_lock()) apply_pending_locked(h);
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

        pd.midi_bytes_length = 0;
        if (midi_bytes && midi_len > 0) {
            // Copy whole messages. A private `F4 ch ctrl hi lo` message (0xF4 is undefined in
            // MIDI) carries a 14-bit controller value from Rust; it goes straight to the rack's
            // NRPM handler, which the engine's byte parser cannot reach.
            const uint32_t cap = static_cast<uint32_t>(sizeof(pd.midi_bytes));
            uint32_t pos = 0;
            while (pos < midi_len) {
                uint32_t len = 1;
                while (pos + len < midi_len && midi_bytes[pos + len] < 0x80) len++;
                const uint8_t *seg = midi_bytes + pos;
                if (seg[0] == kCc14Status) {
                    if (len == 5 && h->sp_is_groovebox) {
                        auto *rack = static_cast<ctagSoundProcessorGrooveBoxRack *>(h->sp);
                        rack->handleMidiControlChangeNRPM(seg[1] & 0x0F, seg[2],
                            static_cast<uint16_t>((seg[3] << 7) | seg[4]));
                    }
                } else if (pd.midi_bytes_length + len <= cap) {
                    std::memcpy(pd.midi_bytes + pd.midi_bytes_length, seg, len);
                    pd.midi_bytes_length += len;
                }
                pos += len;
            }
        }

        h->sp->Process(pd);

        // Gentle safety soft-clip + NaN/Inf guard so DAW buses stay clean
        for (std::size_t i = 0; i < kBlockSamples; i++) {
            float x = buf_interleaved_32x2[i];
            if (!(x == x) || x > 1e6f || x < -1e6f) {
                x = 0.f;
            } else if (x > 1.5f || x < -1.5f) {
                x = std::tanh(x);
            }
            buf_interleaved_32x2[i] = x;
        }
    } catch (...) {
        silence(buf_interleaved_32x2);
        if (!g_logged_process_exception.exchange(true)) {
            // Logged once; printing on the audio thread is acceptable only in this broken state.
            std::fputs("[tbd16-dsp] ctag_engine_process_block32: C++ exception, outputting silence\n", stderr);
        }
    }
}

} // extern "C"
