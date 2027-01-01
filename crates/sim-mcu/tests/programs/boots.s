# Counts the starts of the device and keeps RSTSTAT of each one. It serves no watchdog and has no
# startup, so everything is as the reset leaves it.
    .include "macros.inc"
    .equ COUNT,    0xB0000000           # DLMU of CPU0. RSTSTAT of start n is at COUNT+4n.
    .equ RSTSTAT,  0xF0036050
    .equ TIM0,     0xF0001010           # of STM0. Its last value is at COUNT+40H.

    .section .start, "ax"
    .globl  _start
_start:
    la      a15, RSTSTAT
    ld.w    %d1, [%a15]0
    la      a12, COUNT
    ld.w    %d0, [%a12]0
    addi    %d0, %d0, 1
    st.w    [%a12]0, %d0
    addsc.a %a13, %a12, %d0, 2
    st.w    [%a13]0, %d1
    la      a15, TIM0
1:  ld.w    %d1, [%a15]0
    st.w    [%a12]0x40, %d1
    j       1b
