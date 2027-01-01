# Examples for tricore-sim, and all modules of iLLD for each device.
#
#   make TRICORE_GCC=/path/to/bin/tricore-elf- [-j4]
#
#   make               the same as make all
#   make all           build everything below and run the checks
#   make tc334         build the examples for the TC334 Lite Kit, shared and its own
#   make tc375         the same for the TC375 Lite Kit
#   make cmake-tc334   the same as make tc334 with CMake, also cmake-tc375 and
#                      cmake-NAME
#   make illd          build every iLLD module for each device as a library
#   make examples      build all ELF files, and their A2L and DBC files
#   make NAME          build one example, such as BaseFramework_TC37A, heartbeat
#                      for the TC375 or heartbeat_TC334
#   make goil          fetch goil, which the examples with Trampoline need
#   make check         check the description files and Makefiles. Needs no
#                      compiler for TriCore
#   make test -j4      run the ELF files on tricore-sim, see scenarios/, and test
#                      those with XCP over XCP
#   make clean         remove target/examples and what was built in the folders of
#                      the examples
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
# The examples of this project are written to their own folders, next to the
# Makefile, as NAME_TC334.elf and NAME_TC375.elf. Their objects are in build_tc334
# and build_tc375. The iLLD libraries and the examples of iLLD are written to
# target/examples/TOOLCHAIN, because its submodule is only read.
#
# Requirements: None
# Plans: 33@plans/20270101_023010_examples-gcc-socketcan-dbc.md
# Plans: 35@plans/20270101_181748_examples-per-board-build.md

MAKEFLAGS += --no-builtin-rules
.DEFAULT_GOAL := all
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

.PHONY: help all goil illd examples $(BOARDS) check test clean list

help:
	@sed -n 's/^#   //p' Makefile

# The goals that compile need the submodule, the others do not.
ifneq ($(filter-out help goil check clean clean-% list,$(or $(MAKECMDGOALS),all)),)
ifeq ($(wildcard $(BASESW)),)
$(error examples/$(ILLD) is empty. Run: git submodule update --init examples/$(ILLD))
endif
include mk/rules.mk
include mk/rtos.mk
include mk/cmake.mk
endif

all: illd examples check

illd: $(DEVICES:%=$(OUT)/lib/%/libilld.a)

examples: $(EXAMPLES)

$(foreach b,$(BOARDS),$(eval $(b): $(EXAMPLES_$(b))))

goil:
	@$(TRAMPOLINE_PORT)/get-goil $(GOIL_FOLDER)

# Folders joined with a colon, from a list with spaces.
empty :=
space := $(empty) $(empty)

# AURIX_code_examples has programs of Infineon, which are not built here.
check:
	@$(PYTHON) check --root . --skip AURIX_code_examples --vendor $(ILLD) $(foreach e,$(EXAMPLES),$(e)=$(subst $(space),:,$(strip $($(e).folders))))
	@$(PYTHON) -B -m unittest discover -s tools

# One target for each scenario of an example, so that -j runs them at the same time.
TESTS := $(patsubst scenarios/%.toml,test-%,$(wildcard $(EXAMPLES:%=scenarios/%.toml)))

# The kits have the same parts, so the shared examples do the same on the TC334 as on the TC375. Only what
# differs has a scenario of its own.
# Requirements: None
# Plans: 40@plans/20270101_180222_tc334-lite-kit-sil.md
SCENARIOS_TC334 := $(filter-out $(TESTS:test-%=%),$(EXAMPLES_tc334))
TESTS += $(SCENARIOS_TC334:%=test-%)
$(SCENARIOS_TC334:%=$(OUT)/scenarios/%.toml): $(OUT)/scenarios/%_TC334.toml: scenarios/%.toml Makefile
	@mkdir -p $(@D)
	@sed -e '/^firmware/s|".*"|"$(abspath $($*_TC334.stem).elf)"|' -e '/^firmware/!s/TC375/TC334/' -e 's/"P20\.6"/"P20.9"/' $< > $@

XCP_TESTS := $(foreach e,$(EXAMPLES),$(if $($(e).xcp_test),test-xcp-$(e)))
.PHONY: $(TESTS) $(XCP_TESTS)
test: $(TESTS) $(XCP_TESTS)
$(foreach t,$(TESTS:test-%=%),$(eval test-$(t): $($(t).stem).elf))
$(TESTS): test-%:
	@$(TRICORE_SIM) test $(firstword $(wildcard scenarios/$*.toml) $(OUT)/scenarios/$*.toml)
$(SCENARIOS_TC334:%=test-%): test-%: $(OUT)/scenarios/%.toml
$(foreach t,$(XCP_TESTS:test-xcp-%=%),$(eval test-xcp-$(t): $(addprefix $($(t).stem).,elf a2l)))
$(XCP_TESTS): test-xcp-%:
	@PYTHONPATH=tools $(PYTHON) -B $($*.xcp_test) $(TRICORE_SIM) $^ $($*.board)

list:
	@printf '%s\n' $(EXAMPLES)

# What an example leaves next to its sources. Those of iLLD have nothing there.
outputs = $($(1).build) $(addprefix $($(1).stem).,elf a2l dbc)
CLEAN_ONE := $(EXAMPLES:%=clean-%)
.PHONY: $(CLEAN_ONE)

clean: $(foreach b,$(BOARDS),$(EXAMPLES_$(b):%=clean-%))
	rm -rf $(OUT_ROOT)

$(CLEAN_ONE): clean-%:
	rm -rf $($*.obj) $(call outputs,$*)
