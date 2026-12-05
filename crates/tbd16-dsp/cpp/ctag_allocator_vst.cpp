// Multi-instance-safe replacement for the upstream ctagSPAllocator (which hands out slices of one
// process-wide static pool and therefore supports exactly one sound processor per process).
//
// Each CtagEngineHandle (ctag_ffi.cpp) owns its own CONFIG_SP_FIXED_MEM_ALLOC_SZ arena. Before
// calling ctagSoundProcessorFactory::Create() it binds that arena to the calling thread with
// ctag_vst_bind_arena(arena, size) and unbinds it with ctag_vst_bind_arena(nullptr, 0) afterwards
// (an RAII guard in ctag_ffi.cpp does both).
//
// Upstream usage (verified in vendor/ctag-tbd/components/ctagSoundProcessor): Allocate() is only
// reached from ctagSoundProcessor::operator new, which only runs inside the factory's Create();
// ctagSoundProcessor::operator delete is a no-op ("arena allocator will just reset the arena").
// Hence the policy below:
//   * Arena bound and large enough   -> bump-allocate from the arena (normal case).
//   * Arena bound but too small      -> one aligned heap block for the processor object; it is
//     remembered thread-locally, collected by ctag_ffi.cpp with ctag_vst_take_overflow_alloc()
//     and freed when the engine unloads the processor (vendor delete is a no-op, so nothing else
//     would ever free it). The whole arena stays available for the processor's Init() block.
//   * No arena bound                 -> throw std::bad_alloc. This never happens through the FFI,
//     and refusing guarantees we never silently heap-allocate (and leak) on an arbitrary thread,
//     e.g. the audio thread. The FFI exception barrier turns it into an error code.
// Both fallback paths log once per process to stderr.

#include "ctagSPAllocator.hpp"
#include "ctag_vst_internal.h"

#include <atomic>
#include <cstdint>
#include <cstdio>
#include <cstring>
#include <new>

namespace CTAG::SP {

void *ctagSPAllocator::internalBuffer = nullptr;
void *ctagSPAllocator::buffer1 = nullptr;
void *ctagSPAllocator::buffer2 = nullptr;
std::size_t ctagSPAllocator::totalSize = CONFIG_SP_FIXED_MEM_ALLOC_SZ;
std::size_t ctagSPAllocator::size1 = 0;
std::size_t ctagSPAllocator::size2 = 0;
ctagSPAllocator::AllocationType ctagSPAllocator::allocationType = ctagSPAllocator::AllocationType::STEREO;

namespace {

thread_local void *tl_arena = nullptr;
thread_local std::size_t tl_arena_size = 0;
thread_local void *tl_cur_ptr = nullptr;
thread_local std::size_t tl_remaining = 0;
thread_local void *tl_overflow = nullptr;

std::atomic<bool> g_logged_overflow{false};
std::atomic<bool> g_logged_unbound{false};

void log_once(std::atomic<bool> &flag, const char *msg, std::size_t size) {
    if (!flag.exchange(true)) {
        std::fprintf(stderr, "[tbd16-dsp] ctagSPAllocator: %s (%zu bytes)\n", msg, size);
    }
}

} // namespace

extern "C" void ctag_vst_bind_arena(void *arena, std::size_t size) {
    tl_arena = arena;
    tl_arena_size = arena != nullptr ? size : 0;
    tl_cur_ptr = arena;
    tl_remaining = tl_arena_size;
}

extern "C" void *ctag_vst_take_overflow_alloc(void) {
    void *p = tl_overflow;
    tl_overflow = nullptr;
    return p;
}

void ctagSPAllocator::PrepareAllocation(AllocationType const &type) {
    // allocationType is a process-wide static; ctag_ffi.cpp serialises Create() calls globally.
    allocationType = type;
    if (tl_arena != nullptr) {
        tl_cur_ptr = tl_arena;
        tl_remaining = tl_arena_size;
    }
}

void *ctagSPAllocator::Allocate(std::size_t const &size) {
    // Align every allocation to 16 bytes for SIMD / strict alignment safety on arm64
    std::size_t aligned = (size + 15u) & ~std::size_t(15u);
    if (tl_arena == nullptr) {
        log_once(g_logged_unbound, "allocation requested with no arena bound; refusing", aligned);
        throw std::bad_alloc();
    }
    if (tl_remaining >= aligned) {
        void *ptr = tl_cur_ptr;
        tl_cur_ptr = static_cast<uint8_t *>(tl_cur_ptr) + aligned;
        tl_remaining -= aligned;
        return ptr;
    }
    if (tl_overflow != nullptr) {
        // Only one processor object is created per bound arena; a second overflow cannot be tracked.
        log_once(g_logged_overflow, "second oversized allocation in one arena binding; refusing", aligned);
        throw std::bad_alloc();
    }
    log_once(g_logged_overflow, "arena exhausted, processor object placed on the heap (freed on unload)", aligned);
    void *ptr = ctag_vst::aligned_alloc_bytes(32, aligned);
    if (ptr == nullptr) throw std::bad_alloc();
    std::memset(ptr, 0, aligned);
    tl_overflow = ptr;
    return ptr;
}

std::size_t ctagSPAllocator::GetRemainingBufferSize() {
    return tl_remaining;
}

void *ctagSPAllocator::GetRemainingBuffer() {
    return tl_cur_ptr;
}

} // namespace CTAG::SP
