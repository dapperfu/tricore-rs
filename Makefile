# Packages of tricore-sim. Both are written to target/package and named after
# the Git commit, see packaging/package-name.sh.
#
#   make deb           build tricore-rs[-TAG]~gitDATE.COMMIT[.dirty].deb
#   make win           build the same name as a self-extracting .exe, in an
#                      MSYS2 UCRT64 shell. It extracts to C:\tricore_toolchain
#   make win-deps      install what make win needs, with pacman
#   make package-test  test the package names
#   make package-clean remove the packages and keep the build
#
# PACKAGE_TAG=v1.0.0 selects a tag when several are on the commit.
# PACKAGE_STEM=name replaces tricore-rs at the start of the file name.
#
# Requirements: None
# Plans: 36@plans/20270101_014653_deb-and-windows-packages.md

export PACKAGE_MAINTAINER PACKAGE_STEM PACKAGE_TAG

WIN_PACKAGES := git $(addprefix mingw-w64-ucrt-x86_64-,binutils gcc nsis rust)

.PHONY: help deb win win-deps package-test package-clean

help:
	@sed -n 's/^#   //p' Makefile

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
