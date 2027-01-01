# Builds the benchmarks into elf/, which is in Git:
#
#   make TRICORE_GCC=/path/to/bin/tricore-elf-
#
# The rounds give 100 to 250 million instructions.
#
# Requirements: None
# Plans: 34@plans/20270101_173157_benchmarks-and-style.md
TRICORE_GCC ?= tricore-elf-
FLAGS := -mtc162 -O2 -Wall -Wextra -Werror -ffreestanding -nostdlib -Wl,-T,link.ld -Wl,--build-id=none

KERNELS := empty integer memory calls float branches pad_tc375 pad_qemu

empty:     DEFINES := -DKERNEL=0 -DROUNDS=7
integer:   DEFINES := -DKERNEL=1 -DROUNDS=20000000
memory:    DEFINES := -DKERNEL=2 -DROUNDS=40000
calls:     DEFINES := -DKERNEL=3 -DROUNDS=800
float:     DEFINES := -DKERNEL=4 -DROUNDS=25000000
branches:  DEFINES := -DKERNEL=5 -DROUNDS=25000
pad_tc375: DEFINES := -DKERNEL=6 -DROUNDS=5000000 -DREGISTER=0xF003A024
pad_qemu:  DEFINES := -DKERNEL=6 -DROUNDS=5000000 -DREGISTER=0xF0000000

.PHONY: all $(KERNELS)
all: $(KERNELS)

$(KERNELS):
	mkdir -p elf
	$(TRICORE_GCC)gcc $(FLAGS) $(DEFINES) start.S kernels.c -o elf/$@.elf
