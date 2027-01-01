# Halves fSPB and fSTM after 5 ms, and with GTMDIV = 1 (twice fSPB) also fGTM. Meanwhile three
# timers run and CPU1 waits for an interrupt:
#   CCU60 T12        PWM at P02.0, 100 us, low for 75 us
#   GTM TOM1 ch. 4   PWM at P00.5 (TOUT14), 1 ms, high for 250 us
#   STM1, 15 bits    CPU1 toggles P00.6 by an interrupt every 327.68 us, and waits in between
# CPU0 stops in WAIT with its interrupts off.
    .include "start.inc"
    .include "clock.inc"
    .equ CCU60,           0xF0002A00
    .equ GTM_CLC,         0xF019FD00
    .equ GTM_TOUTSEL1,    0xF019FD64
    .equ GTM_CLS_CLK_CFG, 0xF01000B0
    .equ GTM_CMU_CLK_EN,  0xF0100300
    .equ TGC,             0xF0108830
    .equ CH4,             0xF0108900
    .equ SRC_STM1SR0,     0xF0038308

    .globl  main
main:
    call    clock_init
    endinit_off SCU_WDTCPU0
    reg_write CCU60, 0
    reg_write GTM_CLC, 0
    endinit_on SCU_WDTCPU0

    pin_mode P00, LED2_PIN, PC_PUSH_PULL
    reg_write STM1+STM_CMP0, 0
    reg_write STM1+STM_CMCON, 14
    reg_write STM1+STM_ISCR, 1
    reg_write STM1+STM_ICR, 1
    reg_write SRC_STM1SR0, ((2<<11)|(1<<10)|40) # TOS = 2: CPU1

    reg_write CCU60+0x68, 1
    reg_write CCU60+0x24, 9999
    reg_write CCU60+0x40, 7500
    reg_write CCU60+0x80, 1
    reg_write CCU60+0x78, (1<<6)
    reg_write CCU60+0x78, (1<<1)
    pin_mode P02, 0, (PC_PUSH_PULL+0x38)

    reg_write GTM_CMU_CLK_EN, 0x00800000
    la      a15, GTM_CLS_CLK_CFG
    ld.w    %d0, [%a15]0
    and     %d0, %d0, 3
    ldi     d8, 12500
    mov     %d1, 6250
    eq      %d0, %d0, 2
    sel     %d8, %d0, %d1, %d8
    sh      %d9, %d8, -2
    reg_write CH4, ((1<<12)|(1<<11))
    la      a15, CH4
    st.w    [%a15]4, %d8
    st.w    [%a15]8, %d9
    reg_write TGC+0x08, ((2<<24)|(2<<8))
    reg_write TGC, ((2<<24)|1)
    reg_modify GTM_TOUTSEL1, 0x0F000000, 0x01000000
    pin_mode P00, LED1_PIN, (PC_PUSH_PULL+PC_ALT1)
    reg_write TGC+0x44, (2<<8)
    reg_write TGC+0x4C, (2<<8)

    la      a15, CPU1_CSFR+CPU_PC
    ldi     d15, _start_cpu1
    st.w    [%a15]0, %d15
    reg_modify (CPU1_CSFR+CPU_SYSCON), (1<<24), 0

    ldi     d4, 500000
    call    stm_wait
    endinit_off SCU_WDTS
    ccu_modify SCU_CCUCON0, 0x000F000F, 0x40060006
    endinit_on SCU_WDTS
    disable
1:  wait
    j       1b

    .section .start_cpu1, "ax"
_start_cpu1:
    la      a15, start_cpu1
    ji      %a15
    .section .traptab_cpu1, "ax"
trap_table_cpu1:
    trap_table
    .section .inttab_cpu1, "ax"
vector_table_cpu1:
    .org    vector_table_cpu1+40*32
    svlcx
    la      a14, isr
    ji      %a14

    .section .text_cpu1, "ax"
start_cpu1:
    init_core __USTACK1, __ISTACK1, CSA1, CSA1_END, SCU_WDTCPU1, trap_table_cpu1, vector_table_cpu1
    enable
1:  wait
    j       1b

    .globl  isr
isr:
    pin_toggle P00, LED2_PIN
    la      a15, interrupts
    ld.w    %d0, [%a15]0
    add     %d0, 1
    st.w    [%a15]0, %d0
    rslcx
    rfe

    .section .bss_cpu1, "aw", @nobits
    .p2align 2
    .globl  interrupts
interrupts: .space 4
