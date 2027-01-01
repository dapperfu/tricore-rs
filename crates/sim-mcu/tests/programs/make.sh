#!/bin/sh
# Assembles the programs of the tests. TRICORE_AS is a TriCore GNU assembler. The tests link.
set -eu
cd "$(dirname "$0")"
for source in *.s; do
    "$TRICORE_AS" -mtc162 --no-reloc -I ../../../tricore-firmware/firmware/inc \
        -o "${source%.s}.o" "$source"
done
