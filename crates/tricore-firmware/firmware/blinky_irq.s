# LED1 (P00.5) toggles every 500 ms from the compare interrupt of STM0, after the PLL start.
# The CPU waits in between. Sequence of STM_Interrupt_1_KIT_TC375_LK and IfxStm_initCompare.
    .equ IRQ_PRIO, 40
    .include "start.inc"
    .include "clock.inc"

    .equ TICKS, 50000000        # 500 ms at fSTM = 100 MHz

    .globl  main
main:
    pin_high P00, LED1_PIN
    pin_mode P00, LED1_PIN, PC_PUSH_PULL
    call    clock_init

    reg_modify STM0+STM_ICR, 0x4, 0             # CMP0OS = 0: output IR0
    reg_modify STM0+STM_CMCON, 0x1F1F, 31       # compare all 32 bits of TIM0
# SRC: priority, CPU 0, old request cleared, then enabled.
    reg_modify SRC_STM0SR0, 0x38FF, IRQ_PRIO
    reg_modify SRC_STM0SR0, 0, 0x2000000
    reg_modify SRC_STM0SR0, 0, 0x400
    la      a12, STM0
    ld.w    %d0, [%a12]STM_TIM0
    st.w    [%a12]STM_CMP0, %d0
    mov     %d0, 1
    st.w    [%a12]STM_ISCR, %d0                 # CMP0IRR
    reg_modify STM0+STM_ICR, 0, 1               # CMP0EN
    ld.w    %d0, [%a12]STM_TIM0
    ldi     d1, TICKS
    add     %d0, %d0, %d1
    st.w    [%a12]STM_CMP0, %d0
    enable
idle:
    wait
    j       idle

# The iLLD example moves the compare value and leaves the request flag alone.
    .globl  isr
isr:
    la      a15, STM0
    ld.w    %d0, [%a15]STM_CMP0
    ldi     d1, TICKS
    add     %d0, %d0, %d1
    st.w    [%a15]STM_CMP0, %d0
    pin_toggle P00, LED1_PIN
    la      a15, led_toggles
    ld.w    %d0, [%a15]0
    addi    %d0, %d0, 1
    st.w    [%a15]0, %d0
    rslcx
    rfe

    .section .bss
    .p2align 2
    .globl  led_toggles
led_toggles: .space 4
