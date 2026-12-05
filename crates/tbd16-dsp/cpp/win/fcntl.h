// Windows only: wraps the UCRT <fcntl.h> so that files open in binary mode.
//
// The UCRT's open() defaults to text mode, which turns CR LF into LF on read and would corrupt
// the sample data ctagSampleRom.cpp reads with open(path, O_RDONLY). Every upstream open() call
// here reads binary data, so O_RDONLY carries _O_BINARY for the sources compiled in this crate.
#pragma once

// "<dir>/../ucrt/fcntl.h" only exists for the Windows SDK's ucrt and um include directories.
#include <../ucrt/fcntl.h>

#undef O_RDONLY
#define O_RDONLY (_O_RDONLY | _O_BINARY)
