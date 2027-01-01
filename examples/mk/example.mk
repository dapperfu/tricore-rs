# The Makefile of one example. The folder has the name of the example, and its
# Makefile includes this file:
#
#   make TRICORE_GCC=/path/to/bin/tricore-elf- [-j4]
#
#   make          build the ELF file, and the A2L and DBC file if it needs them
#   make a2l      write the A2L file with the addresses of the program, for XCP
#   make dbc      check and write the DBC file, for CAN. Needs no compiler
#   make test     run it on tricore-sim, see scenarios/, and test it over XCP
#   make clean    remove the files of this example
#
# BOARD=TC334 builds an example of a Lite Kit for that of the TC334, as NAME_TC334.
#
# Files are written to target/examples/TOOLCHAIN as NAME.elf, NAME.a2l and
# NAME.dbc. examples/Makefile has the rules and explains the variables. Paths in
# variables must be absolute.
#
# Requirements: None
# Plans: 33@plans/20270101_145100_makefile-per-example.md
# Plans: 40@plans/20270101_180222_tc334-lite-kit-sil.md

EXAMPLE_MK := $(lastword $(MAKEFILE_LIST))
NAME := $(notdir $(CURDIR))$(addprefix _,$(filter-out TC375,$(BOARD)))
IN_EXAMPLES := --no-print-directory -C $(EXAMPLE_MK:%/mk/example.mk=%)

.DEFAULT_GOAL := all
.PHONY: all a2l dbc test clean help

all:
	@$(MAKE) $(IN_EXAMPLES) $(NAME)

# The description files are next to the source. `make check` finds missing ones.
a2l dbc:
	@$(if $(wildcard *.$@),$(MAKE) $(IN_EXAMPLES) $@-$(NAME),echo "$(NAME) needs no $@ file")

test:
	@$(MAKE) $(IN_EXAMPLES) test-$(NAME) $(if $(wildcard sil_test.py),test-xcp-$(NAME))

clean:
	@$(MAKE) $(IN_EXAMPLES) clean-$(NAME)

help:
	@sed -n 's/^#   //p' $(EXAMPLE_MK)
