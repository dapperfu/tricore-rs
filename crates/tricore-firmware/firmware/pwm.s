# 1 kHz PWM with 25 % high time on P00.5, from GTM TOM1 channel 4 (TOUT14).
# Sequence of GTM_TOM_PWM_1_KIT_TC375_LK and IfxGtm_Tom_Pwm_init.
    .include "start.inc"
    .include "clock.inc"

    .equ GTM_CLC,         0xF019FD00
    .equ GTM_TOUTSEL1,    0xF019FD64
    .equ GTM_CLS_CLK_CFG, 0xF01000B0
    .equ GTM_CMU_CLK_EN,  0xF0100300
# TOM1 global control 0, for channels 0 to 7
    .equ TGC,             0xF0108830
    .equ GLB_CTRL,        0x00
    .equ FUPD_CTRL,       0x08
    .equ ENDIS_CTRL,      0x40
    .equ ENDIS_STAT,      0x44
    .equ OUTEN_CTRL,      0x48
    .equ OUTEN_STAT,      0x4C
# TOM1 channel 4
    .equ CH4,             0xF0108900
    .equ CTRL,            0x00
    .equ SR0,             0x04
    .equ SR1,             0x08
# Two bits per channel: 1 disables, 2 enables.
    .equ CH4_DISABLE,     1<<8
    .equ CH4_ENABLE,      2<<8

    .globl  main
main:
    call    clock_init
    endinit_off SCU_WDTCPU0
    reg_write GTM_CLC, 0
    ld.w    %d15, [%a15]0
    endinit_on SCU_WDTCPU0
    reg_write GTM_CMU_CLK_EN, 0x00800000        # fixed clocks on

# FXCLK1 = cluster clock / 16. The cluster runs at fGTM = 200 MHz, divided by 1 or 2.
    la      a15, GTM_CLS_CLK_CFG
    ld.w    %d0, [%a15]0
    and     %d0, %d0, 3                         # CMU runs on the clock of cluster 0
    ldi     d8, 12500                           # 200 MHz / 16 / 1 kHz
    mov     %d1, 6250
    eq      %d0, %d0, 2
    sel     %d8, %d0, %d1, %d8
    sh      %d9, %d8, -2                        # 25 %
    la      a15, pwm_period
    st.w    [%a15]0, %d8
    st.w    [%a15]4, %d9

    la      a12, TGC
    la      a13, CH4
    ldi     d0, ((1<<12)|(1<<11))
    st.w    [%a13]CTRL, %d0                     # FXCLK1, high for CM1 ticks
# Load period and duty from the shadow registers on the next trigger.
    ldi     d0, ((CH4_ENABLE<<16)|CH4_ENABLE)
    st.w    [%a12]FUPD_CTRL, %d0
    ldi     d0, (CH4_DISABLE<<16)
    st.w    [%a12]GLB_CTRL, %d0                 # hold updates while they change
    st.w    [%a13]SR0, %d8
    st.w    [%a13]SR1, %d9
    ldi     d0, (CH4_ENABLE<<16)
    st.w    [%a12]GLB_CTRL, %d0
    ldi     d0, CH4_ENABLE
    st.w    [%a12]ENDIS_CTRL, %d0
    st.w    [%a12]OUTEN_CTRL, %d0
    mov     %d0, 1
    st.w    [%a12]GLB_CTRL, %d0                 # HOST_TRIG
# The pad: TOUT14 takes selection B, and P00.5 takes the GTM as alternate output 1.
    reg_modify GTM_TOUTSEL1, 0x0F000000, 0x01000000
    pin_mode P00, LED1_PIN, (PC_PUSH_PULL+PC_ALT1)
# Start at once (IfxGtm_Tom_Pwm_start with immediate = TRUE).
    ldi     d0, CH4_ENABLE
    st.w    [%a12]ENDIS_STAT, %d0
    st.w    [%a12]OUTEN_STAT, %d0
    mov     %d0, 1
    st.w    [%a12]GLB_CTRL, %d0
idle:
    j       idle

    .section .bss
    .p2align 2
    .globl  pwm_period, pwm_duty
pwm_period: .space 4                            # FXCLK1 ticks
pwm_duty:   .space 4
