// Internal glue shared by the ZS-16 replacement sources (ctag_ffi.cpp, ctag_allocator_vst.cpp,
// ctag_sample_rom_model_vst.cpp). Not part of the public C ABI in ctag_ffi.h.

#pragma once

#include <cstddef>
#include <cstdint>
#include <cstdlib>

#if defined(_WIN32)
#include <malloc.h>
#endif

namespace ctag_vst {

// Portable aligned allocation: posix_memalign does not exist on Windows (MSVC / MinGW CRT), and
// memory from _aligned_malloc must be released with _aligned_free, never free().
inline void *aligned_alloc_bytes(std::size_t alignment, std::size_t size) noexcept {
#if defined(_WIN32)
    return _aligned_malloc(size, alignment);
#else
    void *ptr = nullptr;
    if (posix_memalign(&ptr, alignment, size) != 0) return nullptr;
    return ptr;
#endif
}

inline void aligned_free_bytes(void *ptr) noexcept {
    if (ptr == nullptr) return;
#if defined(_WIN32)
    _aligned_free(ptr);
#else
    std::free(ptr);
#endif
}

} // namespace ctag_vst

extern "C" {
// ctag_allocator_vst.cpp ---------------------------------------------------------------------
// Binds (arena != nullptr) or unbinds (arena == nullptr) the calling thread's arena used by
// ctagSPAllocator::Allocate. Unbinding frees nothing.
void ctag_vst_bind_arena(void *arena, std::size_t size);
// Returns (and forgets) the heap block handed out on this thread when the bound arena was too
// small for a sound-processor object, or nullptr. Free it with ctag_vst::aligned_free_bytes.
void *ctag_vst_take_overflow_alloc(void);

// ctag_sample_rom_model_vst.cpp --------------------------------------------------------------
// Callers must hold the global sample-state lock exclusively (see ctag_ffi.cpp).
int ctag_vst_set_active_sample_bank(int bank_index);
int ctag_vst_register_user_wav(uint32_t sample_slot, const char *full_path, uint32_t nsamples,
                               uint32_t data_offset, const char *display_name);
}
