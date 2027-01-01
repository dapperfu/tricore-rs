# LED2 (P00.6) follows the button (P00.7, input with pull-up): pressed means lit.
    .include "start.inc"

    .globl  main
main:
    pin_high P00, LED2_PIN
    pin_mode P00, LED2_PIN, PC_PUSH_PULL
    pin_mode P00, BUTTON_PIN, PC_PULL_UP
    la      a12, P00
    la      a13, button_level
    ldi     d8, (1<<LED2_PIN)
    ldi     d9, (1<<(LED2_PIN+16))
poll:
    ld.w    %d0, [%a12]IN
    extr.u  %d0, %d0, BUTTON_PIN, 1
    st.w    [%a13]0, %d0
    sel     %d1, %d0, %d8, %d9  # both are low active, so the level is copied
    st.w    [%a12]OMR, %d1
    j       poll

    .section .bss
    .p2align 2
    .globl  button_level
button_level: .space 4
