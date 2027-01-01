# LED1 (P00.5) toggles every 500 ms, timed by polling STM0.
    .include "start.inc"

    .globl  main
main:
    pin_high P00, LED1_PIN      # off before the driver goes on
    pin_mode P00, LED1_PIN, PC_PUSH_PULL
    call    stm_ticks_per_ms
    ldi     d0, 500
    mul     %d8, %d2, %d0
    la      a12, blinky_ticks
    st.w    [%a12]0, %d8
    la      a13, STM0
    ld.w    %d9, [%a13]STM_TIM0
wait:
    ld.w    %d0, [%a13]STM_TIM0
    sub     %d0, %d0, %d9
    jlt.u   %d0, %d8, wait
    add     %d9, %d9, %d8       # from the last deadline, so that no delay accumulates
    pin_toggle P00, LED1_PIN
    ld.w    %d0, [%a12]4
    addi    %d0, %d0, 1
    st.w    [%a12]4, %d0
    j       wait

    .section .bss
    .p2align 2
    .globl  blinky_ticks, led_toggles
blinky_ticks: .space 4          # STM ticks in 500 ms
led_toggles:  .space 4
