// Windows only: the subset of <unistd.h> the upstream sources use (open/read/lseek/close in
// ctagSampleRom.cpp). The UCRT provides these POSIX names in <io.h>.
#pragma once

#include <io.h>
#include <stddef.h>
#include <stdint.h>

#ifndef _SSIZE_T_DEFINED
#define _SSIZE_T_DEFINED
typedef intptr_t ssize_t;
#endif
