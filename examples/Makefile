# Examples for tricore-sim, and all modules of iLLD for each device.
#
#   make TRICORE_GCC=/path/to/bin/tricore-elf- [-j4]
#
#   make all           build everything below and run the checks
#   make illd          build every iLLD module for each device as a library
#   make examples      build all ELF files
#   make NAME          build one ELF file, such as BaseFramework_TC37A
#   make check         check the description files. Needs no compiler for TriCore
#   make test -j4      run the ELF files on tricore-sim, see scenarios/
#   make clean         remove target/examples
#   make list          show the names of the examples
#
# TRICORE_GCC is the prefix of the tools. Default: tricore-elf-, from the PATH.
# TRICORE_SIM is the simulator of `make test`. Default: target/release/tricore-sim.
# TOOLCHAIN=name selects mk/toolchain-NAME.mk. Default: gcc.
# V=1 shows the commands.
#
# Files are written to target/examples/TOOLCHAIN. The iLLD submodule is only
# read.
#
# Requirements: None
# Plans: 33@plans/20270101_023010_examples-gcc-socketcan-dbc.md

MAKEFLAGS += --no-builtin-rules
.DEFAULT_GOAL := help
.DELETE_ON_ERROR:
.SUFFIXES:

TOOLCHAIN ?= gcc
OUT_ROOT := ../target/examples
OUT := $(OUT_ROOT)/$(TOOLCHAIN)
PYTHON ?= python3

include mk/toolchain-$(TOOLCHAIN).mk
include mk/illd.mk
include mk/examples.mk

TRICORE_SIM ?= ../target/release/tricore-sim

.PHONY: help all illd examples check test clean list

help:
	@sed -n 's/^#   //p' Makefile

# The goals that compile need the submodule, the others do not.
ifneq ($(filter-out help check clean list,$(MAKECMDGOALS)),)
ifeq ($(wildcard $(BASESW)),)
$(error examples/$(ILLD) is empty. Run: git submodule update --init examples/$(ILLD))
endif
include mk/rules.mk
endif

all: illd examples check

illd: $(DEVICES:%=$(OUT)/lib/%/libilld.a)

examples: $(EXAMPLES:%=$(OUT)/%.elf)

# Folders joined with a colon, from a list with spaces.
empty :=
space := $(empty) $(empty)

check:
	@$(PYTHON) check --root . $(foreach e,$(EXAMPLES),$(e)=$(subst $(space),:,$(strip $($(e).folders))))
	@$(PYTHON) -B -m unittest discover -s tools

# One target for each scenario, so that -j runs them at the same time.
TESTS := $(patsubst scenarios/%.toml,test-%,$(sort $(wildcard scenarios/*.toml)))
.PHONY: $(TESTS)
test: $(TESTS)
$(TESTS): test-%: $(OUT)/%.elf
	@$(TRICORE_SIM) test scenarios/$*.toml

list:
	@printf '%s\n' $(EXAMPLES)

clean:
	rm -rf $(OUT_ROOT)
