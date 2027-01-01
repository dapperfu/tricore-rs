#!/bin/sh
# Builds the self-extracting .exe of tricore-sim into target/package and prints
# its path. Run it at the top of the repository, in an MSYS2 UCRT64 shell with
# the packages that "make win-deps" installs.
#
# PACKAGE_STEM  start of the file name, default tricore-rs
# PACKAGE_TAG   see package-name.sh
#
# Requirements: None
# Plans: 35@plans/20270101_014653_deb-and-windows-packages.md
# Plans: 34@plans/20270101_170300_guided-packages.md
set -eu

fail() {
    echo "build-win: $*" >&2
    exit 1
}

[ "${MSYSTEM-}" = UCRT64 ] || fail 'run this in an MSYS2 UCRT64 shell'
for tool in git cargo llvm-profdata strip objdump makensis; do
    command -v "$tool" >/dev/null || fail "$tool is missing, run: make win-deps"
done

package=tricore-rs
out=target/package
stage=$out/win
root=$stage/root

# Git decides the name first, so a bad state fails before the build.
file=$(packaging/package-name.sh file "${PACKAGE_STEM:-$package}" exe)

# crt-static links the GCC runtime into the program.
RUSTFLAGS="${RUSTFLAGS-} -C target-feature=+crt-static"
export RUSTFLAGS
# Rust and LLVM of MSYS2 belong together.
LLVM_PROFDATA=llvm-profdata
export LLVM_PROFDATA
sim=$(packaging/build-guided.sh)

rm -rf "$stage"
install -D -m 755 "$sim" "$root/bin/tricore-sim.exe"
strip --strip-unneeded "$root/bin/tricore-sim.exe"
install -D -m 644 LICENSE "$root/share/doc/$package/LICENSE.txt"

# A DLL from MSYS2 is not on other computers, so the program must not need one.
imports=$(objdump -p "$root/bin/tricore-sim.exe" | sed -n 's/^[[:space:]]*DLL Name: //p' | tr -d '\r')
[ -n "$imports" ] || fail 'objdump listed no DLLs'
for dll in $imports; do
    [ ! -e "$MINGW_PREFIX/bin/$dll" ] || fail "tricore-sim.exe needs $dll from MSYS2"
done

# makensis runs inside the stage so that every path it gets is relative.
cp packaging/windows.nsi "$stage/windows.nsi"
(cd "$stage" && makensis -V2 -WX "-DOUTFILE=$file" windows.nsi) >&2
mv "$stage/$file" "$out/$file"
echo "$out/$file"
