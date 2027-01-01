/*
 * Start and end of a benchmark. The same file runs on the TC375 of tricore-sim and on
 * tricore_testboard of QEMU, so it uses only memory that both have, and never waits
 * for a register that only the TC375 has.
 *
 * Requirements: None
 * Plans: 34@plans/20270101_173157_benchmarks-and-style.md
 */
    .equ CSA, 0xD0008000        # 128 save areas of 64 bytes
    .equ CSA_LINK, 0xD0200      # the same as a link word: segment, then bits 21:6
    .equ STACK, 0xD0008000      # grows down
    .equ WDTCPU0, 0xF003624C
    .equ WDTS, 0xF00362A8
    .equ TEST_DEVICE, 0xF0000000

    .macro constant reg:req, value:req
    movh    %\reg, hi:\value
    addi    %\reg, %\reg, lo:\value
    .endm

# Stops a watchdog. QEMU has none there: it reads 0 and ignores the writes.
    .macro stop_watchdog con0:req
    movh.a  %a15, hi:\con0
    lea     %a15, [%a15]lo:\con0
    ld.w    %d0, [%a15]0
    andn    %d1, %d0, 3
    xor     %d1, %d1, 0xFC      # the password reads back with these bits inverted
    or      %d2, %d1, 1
    st.w    [%a15]0, %d2        # unlock
    or      %d2, %d1, 2
    st.w    [%a15]0, %d2        # ENDINIT = 0
    ld.w    %d0, [%a15]0
    ld.w    %d0, [%a15]4
    or      %d0, %d0, 8
    st.w    [%a15]4, %d0        # CON1.DR
    or      %d2, %d1, 1
    st.w    [%a15]0, %d2        # unlock
    or      %d2, %d1, 3
    st.w    [%a15]0, %d2        # ENDINIT = 1
    .endm

    .section .start, "ax"
    .globl  _start
_start:
    constant d0, 0x980          # supervisor, calls are counted from 0
    mtcr    $psw, %d0
    isync
    movh.a  %sp, hi:STACK
    lea     %sp, [%sp]lo:STACK
    movh.a  %a15, hi:CSA
    lea     %a15, [%a15]lo:CSA
    constant d0, CSA_LINK
    mtcr    $fcx, %d0
    lea     %a14, 126
1:  addi    %d0, %d0, 1
    st.w    [%a15]0, %d0
    lea     %a15, [%a15]64
    loop    %a14, 1b
    mov     %d1, 0
    st.w    [%a15]0, %d1
    mtcr    $lcx, %d0
    isync
    stop_watchdog WDTCPU0
    stop_watchdog WDTS
    constant d4, ROUNDS
    call    kernel

# The result is in d2. tricore-sim stops here. QEMU ends with its low 7 bits as exit status.
    .globl  finish
finish:
    and     %d2, %d2, 127
    movh.a  %a15, hi:TEST_DEVICE
    st.w    [%a15]0, %d2
    j       .
