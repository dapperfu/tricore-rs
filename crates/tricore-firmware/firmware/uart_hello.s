# ASCLIN0 at 115200 8N1, TX P14.0 and RX P14.1: a greeting, then an echo of every byte.
# Sequence of IfxAsclin_Asc_initModule.
    .include "start.inc"
    .include "clock.inc"

    .equ ASC,          0xF0000600
    .equ CLC,          0x00
    .equ ASC_IOCR,     0x04
    .equ TXFIFOCON,    0x0C
    .equ RXFIFOCON,    0x10
    .equ BITCON,       0x14
    .equ FRAMECON,     0x18
    .equ DATCON,       0x1C
    .equ BRG,          0x20
    .equ TXDATA,       0x44
    .equ RXDATA,       0x48
    .equ CSR,          0x4C

# d4 = CLKSEL. CSR.CON, bit 31, follows: 0 for no clock, else 1.
asc_clock:
    la      a15, ASC
    st.w    [%a15]CSR, %d4
    ne      %d1, %d4, 0
1:  ld.w    %d0, [%a15]CSR
    extr.u  %d0, %d0, 31, 1
    jne     %d0, %d1, 1b
    ret

    .globl  main
main:
    call    clock_init
    endinit_off SCU_WDTCPU0
    reg_write ASC+CLC, 0
    ld.w    %d15, [%a15]0       # the read makes the write take effect first
    endinit_on SCU_WDTCPU0

    mov     %d4, 0
    call    asc_clock
    la      a12, ASC
    mov     %d0, 0
    st.w    [%a12]FRAMECON, %d0 # MODE = 0: settings may change
    mov     %d4, 2
    call    asc_clock           # fast clock, 200 MHz
# Bit = 4 samples (OVERSAMPLING = 3), sampled at 3, one sample per bit, PRESCALER = 0.
# 200 MHz * 1 / 434 / 4 = 115207 baud.
    ldi     d0, ((3<<24)|(3<<16))
    st.w    [%a12]BITCON, %d0
    ldi     d0, ((1<<16)|434)
    st.w    [%a12]BRG, %d0
    mov     %d4, 0
    call    asc_clock
    mov     %d0, 0
    st.w    [%a12]ASC_IOCR, %d0 # no loop back, ALTI = 0: ARXA = P14.1
    ldi     d0, ((1<<16)|(1<<9))
    st.w    [%a12]FRAMECON, %d0 # ASC mode, one stop bit, no parity
    mov     %d0, 7
    st.w    [%a12]DATCON, %d0   # 8 bits
    mov     %d0, (1<<6)
    st.w    [%a12]TXFIFOCON, %d0 # one byte per access
    st.w    [%a12]RXFIFOCON, %d0
    pin_mode P14, 1, PC_PULL_UP
    pin_mode P14, 0, (PC_PUSH_PULL+PC_ALT2)
    mov     %d4, 2
    call    asc_clock
    mov     %d0, 0x43           # ENO / ENI and FLUSH
    st.w    [%a12]TXFIFOCON, %d0
    st.w    [%a12]RXFIFOCON, %d0

    la      a13, greeting
next:
    ld.bu   %d4, [%a13+]1
    jeq     %d4, 0, echo
    call    put
    j       next

echo:
    ld.w    %d0, [%a12]RXFIFOCON
    extr.u  %d0, %d0, 16, 5     # FILL
    jeq     %d0, 0, echo
    ld.w    %d4, [%a12]RXDATA
    call    put
    la      a15, echoed
    ld.w    %d0, [%a15]0
    addi    %d0, %d0, 1
    st.w    [%a15]0, %d0
    j       echo

# Queue the byte in d4 when the FIFO has room.
put:
    la      a15, ASC
1:  ld.w    %d0, [%a15]TXFIFOCON
    jnz.t   %d0, 20, 1b         # FILL = 16: full
    st.w    [%a15]TXDATA, %d4
    ret

    .section .rodata
    .globl  greeting
greeting: .asciz "Hello TriCore\r\n"

    .section .bss
    .p2align 2
    .globl  echoed
echoed: .space 4                # bytes sent back
