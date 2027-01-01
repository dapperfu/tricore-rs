# CPU0 goes into idle mode, as IfxPmsPm_setCoreMode does it, until STM0 wakes it. It does so
# without end. STM0 matches every 65536 ticks.
    .equ IRQ_PRIO, 40
    .include "start.inc"
    .equ PMCSR0, 0xF00360C8

    .globl  main
main:
    reg_write SRC_STM0SR0, ((1<<10)|IRQ_PRIO)
    reg_write (STM0+STM_CMP0), 0
    reg_write (STM0+STM_CMCON), 15      # compare 16 bits
    reg_write (STM0+STM_ISCR), 1
    reg_write (STM0+STM_ICR), 1
    enable
    la      a12, interrupts
again:
    endinit_off SCU_WDTCPU0
    reg_modify PMCSR0, 3, 1             # REQSLP: idle
    la      a15, PMCSR0
    ld.w    %d8, [%a15]0                # the first instruction after the wake-up
    st.w    [%a12]4, %d8
    endinit_on SCU_WDTCPU0
    ld.w    %d0, [%a12]8
    addi    %d0, %d0, 1
    st.w    [%a12]8, %d0
    j       again

    .globl  isr
isr:
    la      a15, interrupts
    ld.w    %d0, [%a15]0
    addi    %d0, %d0, 1
    st.w    [%a15]0, %d0
    rslcx
    rfe

    .section .bss
    .p2align 2
    .globl  interrupts, status, wakes
interrupts: .space 4
status:     .space 4
wakes:      .space 4
