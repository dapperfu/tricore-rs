# Packages of tricore-sim. Both are written to target/package and named after
# the Git commit, see packaging/package-name.sh. Both have the guided
# build. Outside of MSYS2 it needs: rustup component add llvm-tools
#
#   make guided        build a faster target/guided/tricore-sim with a profile of
#                      its own runs
#   make deb           build tricore-rs[-TAG]~gitDATE.COMMIT[.dirty].deb
#   make win           build the same name as a self-extracting .exe, in an
#                      MSYS2 UCRT64 shell. It extracts to C:\tricore_toolchain
#   make win-deps      install what make win needs, with pacman
#   make package-test  test the package names
#   make package-clean remove the packages and keep the build
#   make web           build the page docs/sil/index.html. Needs Python 3,
#                      rustup target add wasm32-unknown-unknown, and
#                      cargo install wasm-bindgen-cli --version 0.2.129 --locked
#   make web-programs  build the examples in that page again, for each board, with
#                      TRICORE_GCC=/path/to/bin/tricore-elf-
#   make sil-programs  the same for the programs of aurix-tc375-sil and aurix-tc334-sil
#   make io-lists      write docs/io.md of each board window again
#
# PACKAGE_TAG=v1.0.0 selects a tag when several are on the commit.
# PACKAGE_STEM=name replaces tricore-rs at the start of the file name.
#
# Requirements: None
# Plans: 36@plans/20270101_014653_deb-and-windows-packages.md
# Plans: 32@plans/20270101_165035_profile-guided-build.md
# Plans: 33@plans/20270101_170748_web-sil.md
# Plans: 34@plans/20270101_170748_web-sil.md

export PACKAGE_MAINTAINER PACKAGE_STEM PACKAGE_TAG

WIN_PACKAGES := git $(addprefix mingw-w64-ucrt-x86_64-,binutils gcc llvm-tools nsis rust)

.PHONY: help guided deb win win-deps package-test package-clean io-lists sil-programs web web-programs

help:
	@sed -n 's/^#   //p' Makefile

guided:
	@packaging/build-guided.sh

deb:
	@packaging/build-deb.sh

win:
	@packaging/build-win.sh

win-deps:
	pacman -S --needed --noconfirm $(WIN_PACKAGES)

package-test:
	@packaging/test-package-name.sh

package-clean:
	rm -rf target/package

TRICORE_GCC ?= tricore-elf-
KITS := TC375 TC334
# Those of the page have XCP and a DBC file. NAME_SYSTEM is from examples/rtos.
WEB_PROGRAMS := Full_Board_Demo Blink6 Buttons_Pot_CAN LED_Blink_XCP \
                $(foreach e,SimpleXCPBlink SwitchPwmXCP,$(addprefix $(e)_,FreeRTOS ChibiOS Trampoline))
SIL_PROGRAMS := Hello_World Blink6 Buttons_Pot_CAN LED_Blink_XCP

# The goals in examples/ have the name of the kit at the end, except those of the TC375. The files
# have it for both, in the folder of the example.
SUFFIX_TC334 := _TC334
# $(call example_stem,KIT,NAME): the path of its files, without the kit and the kind. NAME_SYSTEM is in the
# folder NAME/SYSTEM.
example_stem = $(patsubst %/Makefile,%/$(2),$(wildcard examples/shared/*/$(2)/Makefile \
    examples/KIT_A2G_$(1)_LITE/*/$(2)/Makefile examples/rtos/$(subst _,/,$(2))/Makefile))

# $(call copy_programs,KIT,NAMES,FOLDER,COMMAND): with the DBC and A2L files. In the folder, a
# program has the same name for each kit.
define copy_programs
	$(MAKE) -C examples $(2:%=%$(SUFFIX_$(1))) TRICORE_GCC=$(TRICORE_GCC)
	mkdir -p $(3)
	for stem in $(foreach n,$(2),$(call example_stem,$(1),$(n))); do \
		name=$${stem##*/}; \
		from=$${stem}_$(1); \
		$(4) $$from.elf $(3)/$$name.elf || exit 1; \
		for kind in dbc a2l; do \
			if [ -f $$from.$$kind ]; then cp $$from.$$kind $(3)/$$name.$$kind || exit 1; fi; \
		done; \
	done
	chmod 644 $(3)/*

endef

# Purpose: Make the programs of the page and of the windows for each kit from the same examples.
# Rationale: The page gets them without debug information, which is most of their size. The A2L files
# have the addresses of the variables. The windows keep it for GDB.
# Requirements: None
# Plans: 40@plans/20270101_180222_tc334-lite-kit-sil.md
# Plans: 42@plans/20270101_180222_tc334-lite-kit-sil.md
# Plans: 33@plans/20270101_182630_examples-sorted-by-board.md
# Plans: 41@plans/20270101_190325_demo-list-by-rtos.md
web-programs:
	$(foreach k,$(KITS),$(call copy_programs,$(k),$(WEB_PROGRAMS),docs/wasm/programs/$(k),$(TRICORE_GCC)objcopy --strip-debug))

sil-programs:
	$(foreach k,$(KITS),$(call copy_programs,$(k),$(SIL_PROGRAMS),aurix-$(shell echo $(k) | tr A-Z a-z)-sil/programs,cp))

# A test compares these files with the board definitions. Here it writes them.
# Requirements: None
# Plans: 39@plans/20270101_180222_tc334-lite-kit-sil.md
io-lists:
	cd aurix-sil && AURIX_WRITE_IO_LISTS=1 cargo test --quiet -p aurix-kit the_pages_are_current

# The same version as in docs/wasm/Cargo.toml.
WASM_BINDGEN ?= $(or $(shell command -v wasm-bindgen),$(HOME)/.cargo/bin/wasm-bindgen)
WEB_TARGET := docs/wasm/target

web:
	cd docs/wasm && cargo build --release --locked --target wasm32-unknown-unknown --target-dir target
	"$(WASM_BINDGEN)" --target no-modules --no-typescript --out-name sil --out-dir $(WEB_TARGET)/web \
		$(WEB_TARGET)/wasm32-unknown-unknown/release/aurix-sil-web.wasm
	python3 docs/wasm/pack.py docs/wasm/index.html $(WEB_TARGET)/web/sil.js $(WEB_TARGET)/web/sil_bg.wasm docs/sil/index.html
