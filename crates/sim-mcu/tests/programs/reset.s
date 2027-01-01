# Resets the device by software once. RAM keeps its content over an application reset.
    .include "start.inc"
    .equ RSTSTAT,  0xF0036050
    .equ SWRSTCON, 0xF0036060
    .equ MARK,     0xB0000000           # DLMU of CPU0, which the startup does not clear

    .globl  main
main:
    la      a12, MARK
    la      a15, RSTSTAT
    ld.w    %d8, [%a15]0
    ld.w    %d0, [%a12]0
    ldi     d1, 0x600DF00D
    jeq     %d0, %d1, again
    st.w    [%a12]0, %d1
    st.w    [%a12]4, %d8                # RSTSTAT after power-on
    pin_low P00, LED1_PIN
    pin_mode P00, LED1_PIN, PC_PUSH_PULL
    endinit_off SCU_WDTCPU0
    endinit_off SCU_WDTS
    reg_write SWRSTCON, 2               # SWRSTREQ
1:  j       1b
again:
    st.w    [%a12]8, %d8                # RSTSTAT after the software reset
1:  j       1b
