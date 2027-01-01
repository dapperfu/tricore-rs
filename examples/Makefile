# Examples for tricore-sim, and all modules of iLLD for each device.
#
#   make TRICORE_GCC=/path/to/bin/tricore-elf- [-j4]
#
#   make all           build everything below and run the checks
#   make illd          build every iLLD module for each device as a library
#   make examples      build all ELF files, and their A2L and DBC files
#   make NAME          build one example, such as BaseFramework_TC37A
#   make check         check the description files and Makefiles. Needs no
#                      compiler for TriCore
#   make test -j4      run the ELF files on tricore-sim, see scenarios/, and test
#                      those with XCP over XCP
#   make clean         remove target/examples
#   make clean-NAME    remove the files of one example
#   make list          show the names of the examples
#
# The folder of an example has a Makefile too, which calls this one.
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
ifneq ($(filter-out help check clean clean-% list,$(MAKECMDGOALS)),)
ifeq ($(wildcard $(BASESW)),)
$(error examples/$(ILLD) is empty. Run: git submodule update --init examples/$(ILLD))
endif
include mk/rules.mk
endif

all: illd examples check

illd: $(DEVICES:%=$(OUT)/lib/%/libilld.a)

examples: $(EXAMPLES)

# Folders joined with a colon, from a list with spaces.
empty :=
space := $(empty) $(empty)

# AURIX_code_examples has programs of Infineon, which are not built here.
check:
	@$(PYTHON) check --root . --skip AURIX_code_examples --vendor $(ILLD) $(foreach e,$(EXAMPLES),$(e)=$(subst $(space),:,$(strip $($(e).folders))))
	@$(PYTHON) -B -m unittest discover -s tools

# One target for each scenario, so that -j runs them at the same time.
TESTS := $(patsubst scenarios/%.toml,test-%,$(sort $(wildcard scenarios/*.toml)))

# The kits have the same parts, so the examples of the TC334 do the same as those of the TC375. Only what
# differs has a scenario of its own.
# Requirements: None
# Plans: 40@plans/20270101_180222_tc334-lite-kit-sil.md
SCENARIOS_TC334 := $(filter-out $(TESTS:test-%=%),$(KIT_EXAMPLES_TC334))
TESTS += $(SCENARIOS_TC334:%=test-%)
$(SCENARIOS_TC334:%=$(OUT)/scenarios/%.toml): $(OUT)/scenarios/%_TC334.toml: scenarios/%.toml
	@mkdir -p $(@D)
	@sed -e '/^firmware/s|".*"|"../$*_TC334.elf"|' -e 's/TC375/TC334/' -e 's/"P20\.6"/"P20.9"/' $< > $@

XCP_TESTS := $(foreach e,$(EXAMPLES),$(if $($(e).xcp_test),test-xcp-$(e)))
.PHONY: $(TESTS) $(XCP_TESTS)
test: $(TESTS) $(XCP_TESTS)
$(TESTS): test-%: $(OUT)/%.elf
	@$(TRICORE_SIM) test $(firstword $(wildcard scenarios/$*.toml) $(OUT)/scenarios/$*.toml)
$(SCENARIOS_TC334:%=test-%): test-%: $(OUT)/scenarios/%.toml
$(XCP_TESTS): test-xcp-%: $(OUT)/%.elf $(OUT)/%.a2l
	@PYTHONPATH=tools $(PYTHON) -B $($*.xcp_test) $(TRICORE_SIM) $^ $($*.board)

list:
	@printf '%s\n' $(EXAMPLES)

clean:
	rm -rf $(OUT_ROOT)

CLEAN_ONE := $(EXAMPLES:%=clean-%)
.PHONY: $(CLEAN_ONE)
$(CLEAN_ONE): clean-%:
	rm -rf $(OUT)/obj/$*
	rm -f $(addprefix $(OUT)/$*.,elf map a2l dbc)
