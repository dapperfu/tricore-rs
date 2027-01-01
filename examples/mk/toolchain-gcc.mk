# GCC for TriCore, as iLLD configures it in Config_Tricore_Gcc/Config_Gcc.mk.
#
# A toolchain file sets CC, AR, NM, CFLAGS, LDFLAGS, LDLIBS and LINKER, the name of
# the linker script in the base framework of a device. Another toolchain is
# another file, selected with TOOLCHAIN=name.

# Prefix of the tools, with or without a directory: /opt/gcc/bin/tricore-elf-
TRICORE_GCC ?= tricore-elf-

CC := $(TRICORE_GCC)gcc
AR := $(TRICORE_GCC)ar
NM := $(TRICORE_GCC)nm

CFLAGS := -mtc162 -g -gdwarf-3 -O2 -std=c99 -Wall -fno-common \
          -fstrict-volatile-bitfields -ffunction-sections -fdata-sections

# <machine/intrinsics.h>, for a compiler that does not have it.
CFLAGS += -idirafter mk/gcc

# iLLD has its own startup code. -nocrt0 leaves out crt0 alone: _init, which the
# startup code calls, still comes from crti.
LDFLAGS := -mtc162 -nocrt0 -Wl,--gc-sections -Wl,-n
LDLIBS := -lm

LINKER := Config_Tricore_Gcc/Lcf_Gcc_Tricore_Tc.lsl
