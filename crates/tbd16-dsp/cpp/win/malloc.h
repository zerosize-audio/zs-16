// Windows only: stands in for vendor/ctag-tbd/simulator/fake-idf/malloc.h.
//
// fake-idf is on the include path, so without this file the MSVC STL's own `#include <malloc.h>`
// would pick up the unguarded fake-idf stub instead of the C runtime header. This header comes
// first on the include path, pulls in the real UCRT malloc.h and adds the stub's declarations.
#pragma once

// "<dir>/../ucrt/malloc.h" only exists for the Windows SDK's ucrt and um include directories.
#include <../ucrt/malloc.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

struct mallinfo_t {
    uint32_t arena;
    uint32_t ordblks;
    uint32_t smblks;
    uint32_t hblks;
    uint32_t hblkhd;
    uint32_t usmblks;
    uint32_t fsmblks;
    uint32_t uordblks;
    uint32_t fordblks;
    uint32_t keepcost;
};

// Declared for source compatibility only: fake-idf/malloc.c (posix_memalign) is not built on
// Windows, and nothing the plugin compiles calls these.
void *memalign(size_t blocksize, size_t bytes);

#ifdef __cplusplus
}
#endif
