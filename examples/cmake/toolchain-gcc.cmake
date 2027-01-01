# GCC for TriCore. TRICORE_GCC is the prefix of its tools, as for make: -DTRICORE_GCC=/opt/gcc/bin/tricore-elf-
# or the environment variable. The flags come from mk/toolchain-gcc.mk.
#
# Requirements: None
# Plans: 36@plans/20270101_181748_examples-per-board-build.md

if(NOT TRICORE_GCC)
    if(DEFINED ENV{TRICORE_GCC})
        set(TRICORE_GCC $ENV{TRICORE_GCC})
    else()
        set(TRICORE_GCC tricore-elf-)
    endif()
endif()
set(TRICORE_GCC ${TRICORE_GCC} CACHE STRING "Prefix of the tools for TriCore")

set(CMAKE_SYSTEM_NAME Generic)
set(CMAKE_SYSTEM_PROCESSOR tricore)
set(CMAKE_C_COMPILER ${TRICORE_GCC}gcc)

# A program needs the linker script of a device, so the test of the compiler makes a library.
set(CMAKE_TRY_COMPILE_TARGET_TYPE STATIC_LIBRARY)
set(CMAKE_TRY_COMPILE_PLATFORM_VARIABLES TRICORE_GCC)
