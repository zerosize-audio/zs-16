// Multi-instance-safe arena allocator for ctagSoundProcessor in VST3/CLAP/AU plugins.
// Each CtagEngine instance owns its own 512 KB 32-byte-aligned arena buffer and binds it
// via CtagArenaScope before invoking ctagSoundProcessorFactory::Create().

#include "ctagSPAllocator.hpp"
#include <cstdint>
#include <cstdlib>
#include <cstring>
#include <cassert>

namespace CTAG::SP {

void *ctagSPAllocator::internalBuffer = nullptr;
void *ctagSPAllocator::buffer1 = nullptr;
void *ctagSPAllocator::buffer2 = nullptr;
std::size_t ctagSPAllocator::totalSize = CONFIG_SP_FIXED_MEM_ALLOC_SZ;
std::size_t ctagSPAllocator::size1 = 0;
std::size_t ctagSPAllocator::size2 = 0;
ctagSPAllocator::AllocationType ctagSPAllocator::allocationType = ctagSPAllocator::AllocationType::STEREO;

static thread_local void *tl_arena = nullptr;
static thread_local std::size_t tl_arena_size = 0;
static thread_local void *tl_cur_ptr = nullptr;
static thread_local std::size_t tl_remaining = 0;

extern "C" void ctag_vst_bind_arena(void *arena, std::size_t size) {
    tl_arena = arena;
    tl_arena_size = size;
    tl_cur_ptr = arena;
    tl_remaining = size;
}

void ctagSPAllocator::PrepareAllocation(AllocationType const &type) {
    allocationType = type;
    if (tl_arena != nullptr) {
        tl_cur_ptr = tl_arena;
        tl_remaining = tl_arena_size;
    }
}

void *ctagSPAllocator::Allocate(std::size_t const &size) {
    // Align every allocation to 16 bytes for SIMD / strict alignment safety on arm64
    std::size_t aligned = (size + 15u) & ~std::size_t(15u);
    if (tl_arena != nullptr && tl_remaining >= aligned) {
        void *ptr = tl_cur_ptr;
        tl_cur_ptr = static_cast<uint8_t *>(tl_cur_ptr) + aligned;
        tl_remaining -= aligned;
        return ptr;
    }
    // Fallback to aligned heap if an oversized plugin requests more than the arena
    void *ptr = nullptr;
    if (posix_memalign(&ptr, 32, aligned) != 0) return nullptr;
    std::memset(ptr, 0, aligned);
    return ptr;
}

std::size_t ctagSPAllocator::GetRemainingBufferSize() {
    return tl_remaining;
}

void *ctagSPAllocator::GetRemainingBuffer() {
    return tl_cur_ptr;
}

} // namespace CTAG::SP
