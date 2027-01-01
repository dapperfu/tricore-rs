/* Memory that both the TC375 and tricore_testboard of QEMU have.
 *
 * Requirements: None
 * Plans: 34@plans/20270101_173157_benchmarks-and-style.md
 */
ENTRY(_start)
MEMORY
{
    code (rx) : ORIGIN = 0x80000000, LENGTH = 64K
    data (rw) : ORIGIN = 0xD0000000, LENGTH = 16K
}
SECTIONS
{
    .text : { KEEP(*(.start)) *(.text*) *(.rodata*) } > code
    .bss (NOLOAD) : { *(.bss*) *(COMMON) } > data
    /DISCARD/ : { *(.comment) *(.eh_frame) }
}
