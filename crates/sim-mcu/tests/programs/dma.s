# CPU0 only sets things up, then waits. DMA channel 3 copies eight words on a software request.
# STM0 requests channel 5 every 8192 ticks, which writes P00.OMR and so toggles P00.5.
    .include "start.inc"
    .equ CH3, 0xF0012060                # RDCRCR SDCRCR SADR DADR ADICR CHCFGR SHADR CHCSR
    .equ CH5, 0xF00120A0
    .equ TSR5, 0xF0011E14

    .globl  main
main:
    pin_high P00, LED1_PIN
    pin_mode P00, LED1_PIN, PC_PUSH_PULL
    la      a12, CH3
    ldi     d0, source
    st.w    [%a12]8, %d0
    ldi     d0, copy
    st.w    [%a12]12, %d0
    ldi     d0, 0xFF88                  # both addresses count up, no circular buffer
    st.w    [%a12]16, %d0
    ldi     d0, ((2<<21)|(1<<19)|8)     # 32 bits, all moves for one request, 8 transfers
    st.w    [%a12]20, %d0
    ldi     d0, 0x80000000              # SCH
    st.w    [%a12]28, %d0

    la      a12, CH5
    ldi     d0, toggle
    st.w    [%a12]8, %d0
    ldi     d0, (P00+OMR)
    st.w    [%a12]12, %d0
    ldi     d0, ((1<<20)|(1<<21)|0x2288) # of 4 bytes: the addresses stay
    st.w    [%a12]16, %d0
    ldi     d0, ((2<<21)|(1<<20)|1)     # 32 bits, continuous mode, 1 transfer
    st.w    [%a12]20, %d0
    reg_write TSR5, (1<<16)             # ECH: accept hardware requests
    reg_write SRC_STM0SR0, ((1<<11)|(1<<10)|5)  # DMA, enabled, channel 5
    reg_write (STM0+STM_CMP0), 0
    reg_write (STM0+STM_CMCON), 12      # compare 13 bits
    reg_write (STM0+STM_ICR), 1
1:  wait
    j       1b

    .data
    .p2align 2
    .globl  source, toggle
source: .word 1, 2, 3, 4, 5, 6, 7, 0xCAFE
toggle: .word ((1<<LED1_PIN)|(1<<(LED1_PIN+16)))
    .section .bss
    .p2align 2
    .globl  copy
copy:   .space 32
