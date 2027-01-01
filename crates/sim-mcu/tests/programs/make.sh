#!/bin/sh
# Assembles the programs of the tests. TRICORE_AS is a TriCore GNU assembler. The tests link.
set -eu
cd "$(dirname "$0")"
firmware=../../../tricore-firmware/firmware
assemble() {
    "$TRICORE_AS" -mtc162 --no-reloc -I "$firmware/inc" "$@"
}
for source in *.s; do
    assemble -o "${source%.s}.o" "$source"
done
# Programs of the test firmware for a TC36x, which has less memory and no CPU2.
mkdir -p tc36x
for name in blinky_irq uart_hello pwm adc_led can_loop selftest traps; do
    assemble --defsym TC36X=1 -o "tc36x/$name.o" "$firmware/$name.s"
done
