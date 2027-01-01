# Fills the DLMU of CPU1 with zeros (IfxMtu_clearSram, controller 9), then erases and programs
# program flash 1 while the program runs from program flash 0 (Flash_Programming_1_KIT_TC375_LK).
    .include "start.inc"
    .equ MTU_CLC,     0xF0060000
    .equ MEMTEST0,    0xF0060010
    .equ MC9_MCONTROL, 0xF0061904       # MSTATUS is the next halfword
    .equ COMMANDS,    0xAF000000
    .equ SECTOR,      0xA0500000
    .equ STATUS,      0xF8040010        # DMU_HF_STATUS, bit 3 is P1BUSY

    .macro command offset:req, value:req
    reg_write (COMMANDS+\offset), \value
    .endm

    .globl  main
main:
    endinit_off SCU_WDTCPU0
    reg_write MTU_CLC, 0
    endinit_on SCU_WDTCPU0
    endinit_off SCU_WDTS
    reg_modify MEMTEST0, 0, (1<<9)
    la      a13, MC9_MCONTROL
    ldi     d0, 0xC001                  # USERED, SRAM_CLR, START
    st.h    [%a13]0, %d0
    ldi     d0, 0xC000
    st.h    [%a13]0, %d0
1:  ld.h    %d0, [%a13]2
    jz.t    %d0, 0, 1b
    ldi     d0, 0x4000
    st.h    [%a13]0, %d0
    reg_modify MEMTEST0, (1<<9), 0
    endinit_on SCU_WDTS
    la      a12, filled
    mov     %d0, 1
    st.w    [%a12]0, %d0

    endinit_off SCU_WDTS
    command 0xAA50, SECTOR
    command 0xAA58, 1
    command 0xAAA8, 0x80
    command 0xAAA8, 0x50
    endinit_on SCU_WDTS
    dsync
    la      a15, STATUS
    ld.w    %d0, [%a15]0
    st.w    [%a12]4, %d0                # busy
    wait_bit STATUS, 3, 0

    command 0x5554, 0x50                # page mode of the program flash
    .set    _word, 0
    .rept   4
    command 0x55F0, (0x11110000+_word)
    command 0x55F4, (0x22220000+_word)
    .set    _word, _word+1
    .endr
    endinit_off SCU_WDTS
    command 0xAA50, (SECTOR+0x20)
    command 0xAA58, 0
    command 0xAAA8, 0xA0
    command 0xAAA8, 0xAA
    endinit_on SCU_WDTS
    dsync
    wait_bit STATUS, 3, 0
    mov     %d0, 1
    st.w    [%a12]8, %d0
1:  j       1b

    .section .bss
    .p2align 2
    .globl  filled, busy, done
filled: .space 4
busy:   .space 4
done:   .space 4
