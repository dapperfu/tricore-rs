# Build: cd tests/data && tricore-elf-as -mtc162 --debug-prefix-map $PWD=/work blink.s -o blink.o
	.file "blink.c"
	.section .text.main,"ax",@progbits
	.globl main
	.type main,@function
	.file 1 "src/blink.c"
	.file 2 "src/port.h"
main:
	.loc 1 10 0
	mov %d2, 0
	.loc 1 11 3
	mov %d3, 1
	mov %d4, 2
	.loc 2 7 1
	add %d2, %d3
	.loc 1 13 1
	ret
	.size main, .-main
idle:
	nop
	j idle

	.section .rodata,"a",@progbits
	.type table,@object
table:
	.word 0x11223344, main
	.size table, .-table

	.section .bss.count,"aw",@nobits
	.globl count
	.type count,@object
count:
	.space 8
	.size count, .-count
