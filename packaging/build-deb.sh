#!/bin/sh
# Builds the .deb of tricore-sim into target/package and prints its path. Run it
# at the top of the repository.
#
# PACKAGE_STEM        start of the file name, default tricore-rs
# PACKAGE_TAG         see package-name.sh
# PACKAGE_MAINTAINER  Maintainer field, default the user on this host
# LLVM_PROFDATA       see build-guided.sh
#
# Requirements: None
# Plans: 34@plans/20270101_014653_deb-and-windows-packages.md
# Plans: 33@plans/20270101_170300_guided-packages.md
set -eu

package=tricore-rs
out=target/package
stage=$out/deb
root=$stage/root

# Everything Git decides comes first, so a bad state fails before the build.
file=$(packaging/package-name.sh file "${PACKAGE_STEM:-$package}" deb)
upstream=$(cargo pkgid -p tricore-cli | sed 's/.*[#@]//')
version=$(packaging/package-name.sh version "$upstream")
SOURCE_DATE_EPOCH=$(git log -1 --no-show-signature --format=%ct)
export SOURCE_DATE_EPOCH

sim=$(packaging/build-guided.sh)

rm -rf "$stage"
umask 022
install -D -m 755 "$sim" "$root/usr/bin/tricore-sim"
strip --strip-unneeded "$root/usr/bin/tricore-sim"
install -D -m 644 LICENSE "$root/usr/share/doc/$package/copyright"

# dpkg-shlibdeps finds the library versions the program needs. It insists on a
# source control file, and reads only its presence.
mkdir -p "$stage/debian" "$root/DEBIAN"
printf 'Source: %s\n\nPackage: %s\nArchitecture: any\n' "$package" "$package" >"$stage/debian/control"
depends=$(cd "$stage" && dpkg-shlibdeps -O root/usr/bin/tricore-sim | sed -n 's/^shlibs:Depends=//p')
[ -n "$depends" ] || { echo 'build-deb: no library dependencies found' >&2; exit 1; }

cat >"$root/DEBIAN/control" <<CONTROL
Package: $package
Version: $version
Architecture: $(dpkg --print-architecture)
Maintainer: ${PACKAGE_MAINTAINER:-$(id -un) <$(id -un)@$(hostname)>}
Installed-Size: $(du -sk "$root/usr" | cut -f1)
Depends: $depends
Section: devel
Priority: optional
Description: Emulator for Infineon AURIX TC3xx microcontrollers
 tricore-sim runs the ELF file that would be flashed to the chip. The pads that
 the firmware configures are part of the model.
CONTROL

dpkg-deb --root-owner-group --build "$root" "$out/$file" >&2
echo "$out/$file"
