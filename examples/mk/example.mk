# The Makefile of one example. The folder has the name of the example, and its
# Makefile includes this file:
#
#   make TRICORE_GCC=/path/to/bin/tricore-elf- [-j4]
#
#   make              the same as make all
#   make all          build NAME_TC334.elf and NAME_TC375.elf, and the A2L and DBC
#                     files if it needs them. An example in the folder of one kit
#                     has only the file for this kit
#   make tc334        build it for the TC334 Lite Kit only, in build_tc334
#   make tc375        build it for the TC375 Lite Kit only, in build_tc375
#   make cmake-tc334  configure and build in build_tc334 with CMake, also cmake-tc375
#   make a2l          write the A2L files with the addresses of the programs, for XCP
#   make dbc          check and write the DBC files, for CAN. Needs no compiler
#   make test         run both on tricore-sim, see scenarios/, and test them over XCP
#   make test-tc334   the same for one board, also test-tc375
#   make clean        remove the files of this example
#
# examples/Makefile has the rules and explains the variables. Paths in variables
# must be absolute.
#
# Requirements: None
# Plans: 33@plans/20270101_145100_makefile-per-example.md
# Plans: 35@plans/20270101_181748_examples-per-board-build.md
# Plans: 33@plans/20270101_182630_examples-sorted-by-board.md

EXAMPLE_MK := $(lastword $(MAKEFILE_LIST))
NAME ?= $(notdir $(CURDIR))
# Another folder with the description files and the test, when several examples share them.
COMMON ?=
IN_EXAMPLES := --no-print-directory -C $(EXAMPLE_MK:%/mk/example.mk=%)

# The boards of this example: that of the kit whose folder it is in, or all.
ALL_BOARDS := tc334 tc375
KIT := $(filter KIT_A2G_TC%_LITE,$(subst /, ,$(CURDIR)))
BOARDS := $(or $(KIT:KIT_A2G_TC%_LITE=tc%),$(ALL_BOARDS))
OTHER_BOARDS := $(filter-out $(BOARDS),$(ALL_BOARDS))

# The names that examples/Makefile gives the programs.
NAME_tc334 := $(NAME)_TC334
NAME_tc375 := $(NAME)
NAMES := $(foreach b,$(BOARDS),$(NAME_$(b)))
tests = $(1:%=test-%) $(if $(wildcard $(addsuffix /sil_test.py,. $(COMMON))),$(1:%=test-xcp-%))

.DEFAULT_GOAL := all
.PHONY: all $(BOARDS) $(BOARDS:%=cmake-%) a2l dbc test $(BOARDS:%=test-%) clean help
OTHER_GOALS := $(foreach b,$(OTHER_BOARDS),$(b) cmake-$(b) test-$(b))
.PHONY: $(OTHER_GOALS)

# One make for all boards, so that -j runs in one tree and no file is made twice.
all:
	@$(MAKE) $(IN_EXAMPLES) $(NAMES)

$(BOARDS):
	@$(MAKE) $(IN_EXAMPLES) $(NAME_$@)

$(BOARDS:%=cmake-%): cmake-%:
	@$(MAKE) $(IN_EXAMPLES) cmake-$(NAME_$*)

$(OTHER_GOALS):
	@echo "$(NAME) is only for $(KIT)" >&2; exit 1

# The description files are next to the source. `make check` finds missing ones.
a2l dbc:
	@$(if $(wildcard $(NAME).$@ $(addsuffix /*.$@,$(COMMON))),$(MAKE) $(IN_EXAMPLES) $(NAMES:%=$@-%),echo "$(NAME) needs no $@ file")

test:
	@$(MAKE) $(IN_EXAMPLES) $(call tests,$(NAMES))

$(BOARDS:%=test-%): test-%:
	@$(MAKE) $(IN_EXAMPLES) $(call tests,$(NAME_$*))

clean:
	@$(MAKE) $(IN_EXAMPLES) $(NAMES:%=clean-%)

help:
	@sed -n 's/^#   //p' $(EXAMPLE_MK)
