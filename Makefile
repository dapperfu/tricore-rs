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
#   make web-programs  build the examples in that page again, with
#                      TRICORE_GCC=/path/to/bin/tricore-elf-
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

.PHONY: help guided deb win win-deps package-test package-clean web web-programs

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
WEB_PROGRAMS := Hello_World Multicore_Blink ADC_Pot GTM_PWM_Pot Buttons_Pot_CAN LED_Blink_XCP \
                heartbeat Watchdog_Reset Full_Board_Demo
EXAMPLES_OUT := target/examples/gcc

# Without debug information, which is most of their size. The A2L files have the
# addresses of the variables.
web-programs:
	$(MAKE) -C examples $(WEB_PROGRAMS) TRICORE_GCC=$(TRICORE_GCC)
	mkdir -p docs/wasm/programs
	for name in $(WEB_PROGRAMS); do \
		$(TRICORE_GCC)objcopy --strip-debug $(EXAMPLES_OUT)/$$name.elf docs/wasm/programs/$$name.elf || exit 1; \
		for kind in dbc a2l; do \
			if [ -f $(EXAMPLES_OUT)/$$name.$$kind ]; then \
				cp $(EXAMPLES_OUT)/$$name.$$kind docs/wasm/programs/ || exit 1; \
			fi; \
		done; \
	done
	chmod 644 docs/wasm/programs/*

# The same version as in docs/wasm/Cargo.toml.
WASM_BINDGEN ?= $(or $(shell command -v wasm-bindgen),$(HOME)/.cargo/bin/wasm-bindgen)
WEB_TARGET := docs/wasm/target

web:
	cd docs/wasm && cargo build --release --locked --target wasm32-unknown-unknown --target-dir target
	"$(WASM_BINDGEN)" --target no-modules --no-typescript --out-name sil --out-dir $(WEB_TARGET)/web \
		$(WEB_TARGET)/wasm32-unknown-unknown/release/aurix-tc375-sil-web.wasm
	python3 docs/wasm/pack.py docs/wasm/index.html $(WEB_TARGET)/web/sil.js $(WEB_TARGET)/web/sil_bg.wasm docs/sil/index.html
