# For a TC33x, which has one CPU and a DSPR of 192 Kbytes, so start.inc does not fit. CPU0 starts
# the PLLs and then has three timers running with the register values for the TC37x:
#   STM0, compare 16 bits   toggles P00.6 by an interrupt every 655.36 us
#   CCU60 T12               PWM at P02.0, 100 us, low for 75 us
#   GTM TOM1 channel 4      PWM at P00.5 (TOUT14), 1 ms, high for 250 us
# The EVADC converts AN0 without pause.
    .include "regs.inc"
    .include "macros.inc"
    .equ SCU_CCUCON8,     SCU_CCUCON7   # clock.inc writes 0 to it, and a TC33x ends at CCUCON7
    .equ CSA,             0x70010000    # 64 areas
    .equ CCU60,           0xF0002A00
    .equ GTM_CLC,         0xF019FD00
    .equ GTM_TOUTSEL1,    0xF019FD64
    .equ GTM_CLS_CLK_CFG, 0xF01000B0
    .equ GTM_CMU_CLK_EN,  0xF0100300
    .equ TGC,             0xF0108830
    .equ CH4,             0xF0108900
    .equ EVADC,           0xF0020000
    .equ G0,              0xF0020400

    .section .start, "ax"
    .globl  _start
_start:
    la      a15, start
    ji      %a15

    .text
    .p2align 13
vectors:
    .org    vectors+40*32
    svlcx
    la      a14, isr
    ji      %a14

start:
    la      a10, 0x7000F000
    mov.u   %d0, 0x980                  # PSW as in start.inc
    mtcr    $psw, %d0
    isync
    la      a15, CSA
    ldi     d0, ((CSA>>28<<16)|((CSA&0x3FFFC0)>>6))
    mtcr    $fcx, %d0
    addi    %d1, %d0, 60
    mtcr    $lcx, %d1
    lea     %a14, 62
1:  addi    %d0, %d0, 1
    st.w    [%a15]0, %d0
    lea     %a15, [%a15]64
    loop    %a14, 1b
    mov     %d0, 0
    st.w    [%a15]0, %d0
    dsync
    isync
    endinit_off SCU_WDTCPU0
    reg_modify SCU_WDTCPU0+4, 0, 8      # CON1.DR
    ldi     d0, vectors
    mtcr    $biv, %d0
    ldi     d0, 0x70008000
    mtcr    $isp, %d0
    isync
    reg_write CCU60, 0
    reg_write GTM_CLC, 0
    reg_write EVADC, 0
    endinit_on SCU_WDTCPU0
    endinit_off SCU_WDTS
    reg_modify SCU_WDTS+4, 0, 8
    reg_modify EVADC+0x88, 0x10001, 0
    endinit_on SCU_WDTS
    call    clock_init

    pin_mode P00, LED2_PIN, PC_PUSH_PULL
    reg_write STM0+STM_CMP0, 0
    reg_write STM0+STM_CMCON, 15
    reg_write STM0+STM_ISCR, 1
    reg_write STM0+STM_ICR, 1
    reg_write SRC_STM0SR0, ((1<<10)|40)

    reg_write CCU60+0x68, 1             # T12MSEL: compare mode of CC60
    reg_write CCU60+0x24, 9999
    reg_write CCU60+0x40, 7500          # CC60SR: passive for 7500 clocks
    reg_write CCU60+0x80, 1             # MODCTR: CC60
    reg_write CCU60+0x78, (1<<6)
    reg_write CCU60+0x78, (1<<1)
    pin_mode P02, 0, (PC_PUSH_PULL+0x38) # alternate output 7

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

    reg_modify G0+0x80, 3, 0
    reg_modify G0+0x88, 0x1F00000, (7<<20)
    reg_modify G0+0x84, 0, (1<<24)
    reg_write G0+0xA0, 14
    reg_write G0+0x100, (1<<23)
    reg_write G0+0x104, (1<<10)
    reg_modify G0+0x80, 0, 3
    ldi     d4, 1000
    call    stm_wait
    reg_write G0+0x104, 1
    reg_write G0+0x110, (1<<5)
    reg_write G0+0x104, ((1<<9)|1)
    enable
    la      a12, G0+0x300
    la      a13, result
1:  ld.w    %d0, [%a12]0
    jz.t    %d0, 31, 1b
    st.w    [%a13]0, %d0
    j       1b

isr:
    pin_toggle P00, LED2_PIN
    rslcx
    rfe

# These two are in start.inc for the other programs.
    .globl  wdt_endinit
wdt_endinit:
    ld.w    %d0, [%a4]0
    andn    %d1, %d0, 3
    xor     %d1, %d1, 0xFC
    jz.t    %d0, 1, 1f
    or      %d2, %d1, 1
    st.w    [%a4]0, %d2
1:  or      %d1, %d1, 2
    or      %d1, %d1, %d4
    st.w    [%a4]0, %d1
2:  ld.w    %d0, [%a4]0
    and     %d0, %d0, 1
    jne     %d0, %d4, 2b
    ret

    .globl  stm_wait
stm_wait:
    la      a15, STM0
    ld.w    %d0, [%a15]STM_TIM0
1:  ld.w    %d1, [%a15]STM_TIM0
    sub     %d1, %d1, %d0
    jlt.u   %d1, %d4, 1b
    ret

    .include "clock.inc"

    .section .bss
    .p2align 2
    .globl  result
result: .space 4
