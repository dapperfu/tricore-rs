# The reactions of the SMU to software alarm 0, ALM10[0]. The test puts the action code into MODE:
# 2 is interrupt set 0, 5 the NMI, 6 a reset. Sequences of SMU_Emergency_Stop_Alarm_1 and
# SMU_Reset_Alarm_1_KIT_TC375_LK.
    .equ IRQ_PRIO, 40
    .include "start.inc"
    .equ MODE,         0xB0000100       # DLMU of CPU0, which the startup does not clear
    .equ STARTS,       0xB0000104
    .equ CAUSE,        0xB0000108       # RSTSTAT of the last start
    .equ RSTSTAT,      0xF0036050
    .equ RSTCON,       0xF0036058
    .equ TRAPDIS0,     0xF0036130
    .equ P00_ESR,      0xF003A050
    .equ SMU_AGC,      0xF003682C
    .equ SMU_AG10CF0,  0xF0036978
    .equ SMU_AEX,      0xF0036870
    .equ SRC_SMU0,     0xF00388D0

    .globl  main
main:
    la      a12, MODE
    la      a15, RSTSTAT
    ld.w    %d0, [%a15]0
    st.w    [%a12]8, %d0
    ld.w    %d0, [%a12]4
    addi    %d0, %d0, 1
    st.w    [%a12]4, %d0
    jeq     %d0, 2, wait_here

    pin_low P00, LED1_PIN
    pin_mode P00, LED1_PIN, PC_PUSH_PULL
    endinit_off SCU_WDTCPU0
    reg_write P00_ESR, (1<<LED1_PIN)    # the emergency stop takes the pin away
    reg_modify TRAPDIS0, 8, 0           # SMU trap to CPU0
    endinit_on SCU_WDTCPU0
    reg_write SRC_SMU0, ((1<<10)|IRQ_PRIO)

    endinit_off SCU_WDTS
    reg_modify RSTCON, 0xC0, 0x40       # SMU: system reset
    reg_write SMU_KEYS, 0xBC
    reg_write SMU_AGC, ((1<<24)|1)      # PES with interrupt set 0, which is SR0
    la      a15, SMU_AG10CF0
    ld.w    %d8, [%a12]0
    extr.u  %d0, %d8, 0, 1
    extr.u  %d1, %d8, 1, 1
    extr.u  %d2, %d8, 2, 1
    st.w    [%a15]0, %d0
    st.w    [%a15]4, %d1
    st.w    [%a15]8, %d2
    reg_write SMU_KEYS, 0
    endinit_on SCU_WDTS
    enable
    reg_write SMU_CMD, 0                # start
    reg_write SMU_CMD, 6                # software alarm 0
wait_here:
    wait
    j       wait_here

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
    .globl  interrupts
interrupts: .space 4
