cmake_minimum_required(VERSION 3.16)
project(tbd16_ctag_dsp LANGUAGES C CXX)

set(CMAKE_CXX_STANDARD 17)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
set(CMAKE_POSITION_INDEPENDENT_CODE ON)

# build.rs passes CTAG_ROOT explicitly (after checking the submodules are present).
if(NOT DEFINED CTAG_ROOT)
    set(CTAG_ROOT "${CMAKE_CURRENT_SOURCE_DIR}/../../../vendor/ctag-tbd")
endif()
set(SIM_DIR "${CTAG_ROOT}/simulator")
set(COMP_DIR "${CTAG_ROOT}/components")
set(SP_DIR "${COMP_DIR}/ctagSoundProcessor")

add_definitions(
    -DRAPIDJSON_ALLOCATOR_DEFAULT_CHUNK_CAPACITY=16384
    -DRAPIDJSON_HAS_STDSTRING=1
    -DTBD_SIM=1
    -DMUTABLE_STD_CPP
    -DCONFIG_DSP_ANSI=1
    -DN_CVS=4
    -DN_TRIGS=2
    -DCONFIG_MAX_ALLOC_BYTES_PSRAM_SAMPLE_DATA=29360128
    -DCONFIG_SP_FIXED_MEM_ALLOC_SZ=524288
    -DCONFIG_MAX_SAMPLES_IN_SAMPLE_ROM=1024
)

if(MSVC)
    # clang-cl (build.rs selects the ClangCL toolset): cl.exe itself cannot compile the GCC-style
    # upstream sources.
    add_compile_options(/O2 /EHsc /bigobj /utf-8 /wd4244 /wd4267 /wd4305 /wd4996 /wd4018 /wd4146 /wd4838)
    add_compile_definitions(_USE_MATH_DEFINES NOMINMAX WIN32_LEAN_AND_MEAN _CRT_SECURE_NO_WARNINGS)
else()
    add_compile_options(-O3 -Wno-unused-local-typedefs -Wno-unused-variable -Wno-shift-negative-value -Wno-deprecated-declarations)
    if(WIN32)
        add_compile_definitions(_USE_MATH_DEFINES NOMINMAX WIN32_LEAN_AND_MEAN)
    endif()
endif()

# On Windows, cpp/win goes ahead of fake-idf on the include path (see cpp/win/malloc.h).
if(WIN32)
    set(WIN_SHIM_DIR "${CMAKE_CURRENT_SOURCE_DIR}/win")
else()
    set(WIN_SHIM_DIR "")
endif()

# ---- esp-dsp ----
set(ESP_DSP_DIR "${SIM_DIR}/esp-dsp")
set(ESP_DSP_SRC_FILES
    "${ESP_DSP_DIR}/modules/common/misc/dsps_pwroftwo.cpp"
    "${ESP_DSP_DIR}/modules/dotprod/float/dsps_dotprod_f32_ansi.c"
    "${ESP_DSP_DIR}/modules/dotprod/float/dsps_dotprode_f32_ansi.c"
    "${ESP_DSP_DIR}/modules/dotprod/fixed/dsps_dotprod_s16_ansi.c"
    "${ESP_DSP_DIR}/modules/math/mulc/float/dsps_mulc_f32_ansi.c"
    "${ESP_DSP_DIR}/modules/math/addc/float/dsps_addc_f32_ansi.c"
    "${ESP_DSP_DIR}/modules/math/add/float/dsps_add_f32_ansi.c"
    "${ESP_DSP_DIR}/modules/math/sub/float/dsps_sub_f32_ansi.c"
    "${ESP_DSP_DIR}/modules/math/mul/float/dsps_mul_f32_ansi.c"
    "${ESP_DSP_DIR}/modules/support/misc/dsps_d_gen.c"
    "${ESP_DSP_DIR}/modules/support/misc/dsps_h_gen.c"
    "${ESP_DSP_DIR}/modules/support/misc/dsps_tone_gen.c"
    "${ESP_DSP_DIR}/modules/support/view/dsps_view.cpp"
    "${ESP_DSP_DIR}/modules/windows/hann/float/dsps_wind_hann_f32.c"
    "${ESP_DSP_DIR}/modules/windows/blackman/float/dsps_wind_blackman_f32.c"
    "${ESP_DSP_DIR}/modules/windows/blackman_harris/float/dsps_wind_blackman_harris_f32.c"
    "${ESP_DSP_DIR}/modules/windows/blackman_nuttall/float/dsps_wind_blackman_nuttall_f32.c"
    "${ESP_DSP_DIR}/modules/windows/nuttall/float/dsps_wind_nuttall_f32.c"
    "${ESP_DSP_DIR}/modules/windows/flat_top/float/dsps_wind_flat_top_f32.c"
    "${ESP_DSP_DIR}/modules/conv/float/dsps_conv_f32_ansi.c"
    "${ESP_DSP_DIR}/modules/conv/float/dsps_corr_f32_ansi.c"
    "${ESP_DSP_DIR}/modules/conv/float/dsps_ccorr_f32_ansi.c"
    "${ESP_DSP_DIR}/modules/iir/biquad/dsps_biquad_f32_ansi.c"
    "${ESP_DSP_DIR}/modules/iir/biquad/dsps_biquad_gen_f32.c"
    "${ESP_DSP_DIR}/modules/fir/float/dsps_fir_f32_ansi.c"
    "${ESP_DSP_DIR}/modules/fir/float/dsps_fir_init_f32.c"
    "${ESP_DSP_DIR}/modules/fir/float/dsps_fird_f32_ansi.c"
    "${ESP_DSP_DIR}/modules/fir/float/dsps_fird_init_f32.c"
)

set(ESP_DSP_INC_DIRS
    "${ESP_DSP_DIR}/modules/dotprod/include"
    "${ESP_DSP_DIR}/modules/support/include"
    "${ESP_DSP_DIR}/modules/windows/include"
    "${ESP_DSP_DIR}/modules/windows/hann/include"
    "${ESP_DSP_DIR}/modules/windows/blackman/include"
    "${ESP_DSP_DIR}/modules/windows/blackman_harris/include"
    "${ESP_DSP_DIR}/modules/windows/blackman_nuttall/include"
    "${ESP_DSP_DIR}/modules/windows/nuttall/include"
    "${ESP_DSP_DIR}/modules/windows/flat_top/include"
    "${ESP_DSP_DIR}/modules/iir/include"
    "${ESP_DSP_DIR}/modules/fir/include"
    "${ESP_DSP_DIR}/modules/math/include"
    "${ESP_DSP_DIR}/modules/math/add/include"
    "${ESP_DSP_DIR}/modules/math/sub/include"
    "${ESP_DSP_DIR}/modules/math/mul/include"
    "${ESP_DSP_DIR}/modules/math/addc/include"
    "${ESP_DSP_DIR}/modules/math/mulc/include"
    "${ESP_DSP_DIR}/modules/matrix/include"
    "${ESP_DSP_DIR}/modules/fft/include"
    "${ESP_DSP_DIR}/modules/dct/include"
    "${ESP_DSP_DIR}/modules/conv/include"
    "${ESP_DSP_DIR}/modules/common/include"
)

add_library(esp_dsp STATIC ${ESP_DSP_SRC_FILES})
target_include_directories(esp_dsp PRIVATE ${WIN_SHIM_DIR} ${ESP_DSP_INC_DIRS} "${SIM_DIR}/fake-idf")

# ---- mutable (Plaits, Braids, Rings, Clouds, Tides2) ----
set(MUT_DIR "${COMP_DIR}/mutable/eurorack")
file(GLOB MUTABLE_SRCS
    "${MUT_DIR}/plaits/dsp/*.cc"
    "${MUT_DIR}/plaits/dsp/chords/*.cc"
    "${MUT_DIR}/plaits/dsp/engine/*.cc"
    "${MUT_DIR}/plaits/dsp/engine2/*.cc"
    "${MUT_DIR}/plaits/dsp/fm/*.cc"
    "${MUT_DIR}/plaits/dsp/fx/*.cc"
    "${MUT_DIR}/plaits/dsp/oscillator/*.cc"
    "${MUT_DIR}/plaits/dsp/speech/*.cc"
    "${MUT_DIR}/plaits/dsp/physical_modelling/*.cc"
    "${MUT_DIR}/plaits/resources.cc"
    "${MUT_DIR}/rings/dsp/fm_voice.cc"
    "${MUT_DIR}/rings/dsp/part.cc"
    "${MUT_DIR}/rings/dsp/string_synth_part.cc"
    "${MUT_DIR}/rings/dsp/string.cc"
    "${MUT_DIR}/rings/dsp/resonator.cc"
    "${MUT_DIR}/rings/resources.cc"
    "${MUT_DIR}/tides2/poly_slope_generator.cc"
    "${MUT_DIR}/tides2/ramp/ramp_extractor.cc"
    "${MUT_DIR}/tides2/resources.cc"
    "${MUT_DIR}/clouds/resources.cc"
    "${MUT_DIR}/clouds/dsp/correlator.cc"
    "${MUT_DIR}/clouds/dsp/granular_processor.cc"
    "${MUT_DIR}/clouds/dsp/mu_law.cc"
    "${MUT_DIR}/clouds/dsp/pvoc/frame_transformation.cc"
    "${MUT_DIR}/clouds/dsp/pvoc/phase_vocoder.cc"
    "${MUT_DIR}/clouds/dsp/pvoc/stft.cc"
    "${MUT_DIR}/stmlib/utils/random.cc"
    "${MUT_DIR}/stmlib/dsp/atan.cc"
    "${MUT_DIR}/stmlib/dsp/units.cc"
    "${MUT_DIR}/braids/resources.cc"
    "${MUT_DIR}/braids/analog_oscillator.cc"
    "${MUT_DIR}/braids/digital_oscillator.cc"
    "${MUT_DIR}/braids/macro_oscillator.cc"
    "${MUT_DIR}/braids/quantizer.cc"
)
add_library(mutable STATIC ${MUTABLE_SRCS})
target_include_directories(mutable PRIVATE "${MUT_DIR}" "${SP_DIR}")
if(MSVC)
    target_compile_options(mutable PRIVATE /fp:fast)
else()
    target_compile_options(mutable PRIVATE -ffast-math)
endif()

# ---- Generate ctagSoundProcessorFactory.hpp + plugin ID list ----
file(GLOB SOUND_PROCESSORS "${SP_DIR}/ctagSoundProcessor*.cpp")
list(SORT SOUND_PROCESSORS)
file(MAKE_DIRECTORY "${CMAKE_BINARY_DIR}/gen_include")

set(SP_INCLUDES "")
set(BIG_IF "")
set(PLUGIN_ID_LIST "")
foreach(VAR ${SOUND_PROCESSORS})
    get_filename_component(MYFILE_WITHOUT_EXT ${VAR} NAME_WE)
    string(REGEX REPLACE "\\.[^.]*$" "" MYFILE_WITHOUT_EXT ${MYFILE_WITHOUT_EXT})
    string(REGEX REPLACE "ctagSoundProcessor+" "" SP_ID ${MYFILE_WITHOUT_EXT})
    set(SP_INCLUDES "${SP_INCLUDES}#include \"${MYFILE_WITHOUT_EXT}.hpp\"\n")
    set(BIG_IF "${BIG_IF}if(type.compare(\"${SP_ID}\") == 0) processor = new ${MYFILE_WITHOUT_EXT}();\n")
    set(PLUGIN_ID_LIST "${PLUGIN_ID_LIST}    \"${SP_ID}\",\n")
endforeach()

file(WRITE "${CMAKE_BINARY_DIR}/gen_include/ctagSoundProcessors.hpp" "${SP_INCLUDES}")
file(WRITE "${CMAKE_BINARY_DIR}/gen_include/ctagPluginIds.hpp" "#pragma once\nstatic const char* kCtagPluginIds[] = {\n${PLUGIN_ID_LIST}    nullptr\n};\n")
configure_file("${SP_DIR}/ctagSoundProcessorFactory.hpp.in" "${CMAKE_BINARY_DIR}/gen_include/ctagSoundProcessorFactory.hpp" @ONLY)

# ---- ctagSoundProcessor sources (with multi-instance safe allocator!) ----
file(GLOB CTAG_SP_SRCS
    "${SP_DIR}/*.cpp"
    "${SP_DIR}/helpers/*.cpp"
    "${SP_DIR}/gverb/*.c"
    "${SP_DIR}/freeverb/*.cc"
    "${SP_DIR}/freeverb3/*.cpp"
    "${SP_DIR}/polypad/*.cpp"
    "${SP_DIR}/filters/*.cpp"
    "${SP_DIR}/fx/*.cpp"
    "${SP_DIR}/tesselode/*.cpp"
    "${SP_DIR}/airwindows/*.cpp"
    "${SP_DIR}/synthesis/*.cpp"
    "${SP_DIR}/vult/*.cpp"
    "${SP_DIR}/memory/*.c"
    "${SP_DIR}/SimpleComp/*.cpp"
    "${SP_DIR}/rack/*.cpp"
)
# Replace single-instance static pool allocator, hardcoded-path sample ROM model and
# non-atomic JSON store with plugin-safe versions
list(FILTER CTAG_SP_SRCS EXCLUDE REGEX "ctagSPAllocator\\.cpp$")
list(FILTER CTAG_SP_SRCS EXCLUDE REGEX "ctagSampleRomModel\\.cpp$")
list(FILTER CTAG_SP_SRCS EXCLUDE REGEX "ctagDataModelBase\\.cpp$")

set(FAKE_IDF_SRCS
    "${SIM_DIR}/fake-idf/esp_heap_caps.c"
    # esp_spi_flash.c is replaced by the SPI-flash emulation in ctag_ffi.cpp (lock-aware, reads the
    # sample-rom file outside the global lock).
    "${SIM_DIR}/fake-idf/esp_flash.c"
    "${SIM_DIR}/fake-idf/malloc.c"
)
if(WIN32)
    # Uses posix_memalign, and nothing built here calls memalign or mallinfo.
    list(REMOVE_ITEM FAKE_IDF_SRCS "${SIM_DIR}/fake-idf/malloc.c")
endif()

add_library(ctag_ffi STATIC
    ${CTAG_SP_SRCS}
    ${FAKE_IDF_SRCS}
    "${CMAKE_CURRENT_SOURCE_DIR}/ctag_allocator_vst.cpp"
    "${CMAKE_CURRENT_SOURCE_DIR}/ctag_sample_rom_model_vst.cpp"
    "${CMAKE_CURRENT_SOURCE_DIR}/ctag_data_model_base_vst.cpp"
    "${CMAKE_CURRENT_SOURCE_DIR}/ctag_ffi.cpp"
)

target_include_directories(ctag_ffi PRIVATE
    ${WIN_SHIM_DIR}
    "${SP_DIR}"
    "${CMAKE_BINARY_DIR}/gen_include"
    "${COMP_DIR}/rapidjson"
    "${COMP_DIR}/mutable/eurorack"
    "${COMP_DIR}/moog/MoogLadders/src"
    "${SIM_DIR}/fake-idf"
    ${ESP_DSP_INC_DIRS}
    "${CMAKE_CURRENT_SOURCE_DIR}"
)

target_link_libraries(ctag_ffi PUBLIC mutable esp_dsp)

install(TARGETS ctag_ffi mutable esp_dsp ARCHIVE DESTINATION lib)
