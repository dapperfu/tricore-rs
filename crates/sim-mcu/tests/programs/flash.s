# Erases sector 1 of data flash 0, programs one page of it and reads it back, as
# Flash_Programming_1_KIT_TC375_LK does.
    .include "start.inc"
    .equ COMMANDS, 0xAF000000
    .equ SECTOR,   0xAF001000
    .equ STATUS,   0xF8040010           # DMU_HF_STATUS, bit 0 is D0BUSY

    .macro command offset:req, value:req
    reg_write (COMMANDS+\offset), \value
    .endm

    .globl  main
main:
    la      a12, before
    la      a13, SECTOR
    ld.w    %d0, [%a13]0
    st.w    [%a12]0, %d0

    endinit_off SCU_WDTS
    command 0xAA50, SECTOR
    command 0xAA58, 1
    command 0xAAA8, 0x80
    command 0xAAA8, 0x50
    endinit_on SCU_WDTS
    dsync
    la      a15, STATUS
    ld.w    %d8, [%a15]0
    st.w    [%a12]4, %d8                # busy
    wait_bit STATUS, 0, 0
    ld.w    %d0, [%a13]0
    st.w    [%a12]8, %d0                # erased

    command 0x5554, 0x5D
    wait_bit STATUS, 0, 0
    command 0x55F0, 0x12345678
    command 0x55F4, 0x9ABCDEF0
    endinit_off SCU_WDTS
    command 0xAA50, (SECTOR+8)
    command 0xAA58, 0
    command 0xAAA8, 0xA0
    command 0xAAA8, 0xAA
    endinit_on SCU_WDTS
    dsync
    wait_bit STATUS, 0, 0
    ld.d    %e0, [%a13]8
    st.d    [%a12]16, %e0
    mov     %d0, 1
    st.w    [%a12]12, %d0
1:  j       1b

    .section .bss
    .p2align 3
    .globl  before, busy, erased, done, page
before: .space 4
busy:   .space 4
erased: .space 4
done:   .space 4
page:   .space 8
