#!/bin/sh
# Builds tricore-sim with a profile of its own runs, and prints its path. Run it
# at the top of the repository. It takes two release builds and a few runs.
#
# LLVM_PROFDATA  tool that fits rustc, default that of the rustup component
#                llvm-tools. Rust from elsewhere needs this variable
# RUSTFLAGS      more flags for both builds
#
# Requirements: None
# Plans: 31@plans/20270101_165035_profile-guided-build.md
# Plans: 31@plans/20270101_170300_guided-packages.md
set -eu

fail() {
    echo "build-guided: $*" >&2
    exit 1
}

# In MSYS2 the compiler is a Windows program and needs a path such as D:/a.
top=$PWD
if command -v cygpath >/dev/null; then top=$(cygpath -m "$top"); fi
out=$top/target/guided
records=$out/records
profile=$out/profile.profdata
flags=${RUSTFLAGS-}

# RUSTFLAGS cannot hold a path with a blank.
case $out in
*[[:space:]]*) fail "the path $out has a blank" ;;
esac
profdata=${LLVM_PROFDATA:-$(rustc --print target-libdir)/../bin/llvm-profdata}
command -v "$profdata" >/dev/null ||
    fail 'llvm-profdata is missing, run: rustup component add llvm-tools, or set LLVM_PROFDATA'
host=$(rustc -vV | tr -d '\r' | sed -n 's/^host: //p')
case $host in
*windows*) exe=.exe ;;
*) exe= ;;
esac

# With --target the flags do not reach build scripts and macros, which would
# leave records of their own.
build() {
    RUSTFLAGS="$flags $2" cargo build --release --locked -p tricore-cli \
        --target "$host" --target-dir "$out/$1" >&2
    sim=$out/$1/$host/release/tricore-sim$exe
}

rm -rf "$records"
build record "-Cprofile-generate=$records"

# Only programs in Git, so that each build records the same.
"$sim" test scenarios/*.toml >&2
"$sim" run crates/tricore-firmware/elf/bench.elf --time 100ms >&2

"$profdata" merge -o "$profile" "$records"

# A few waiting loops make most of the counts. By default LLVM then takes the
# models of many peripherals for rarely used code, and they become slower than
# without a profile. So the code for 99.99 % of the counts is hot, not for 99 %.
build use "-Cprofile-use=$profile -Cllvm-args=-profile-summary-cutoff-hot=999900"

cp "$sim" "$out/tricore-sim$exe"
echo "$out/tricore-sim$exe"
