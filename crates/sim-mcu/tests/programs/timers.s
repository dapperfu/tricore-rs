# Four timers that request interrupts or conversions, each as the iLLD example of its module does:
#   CCU60 T12   every 100 us   CPU0              CCU6_Interrupt_1_KIT_TC375_LK
#   GPT120 T3   every 200 us   CPU0, reload T2   GPT12_Timer_Interrupt_1_KIT_TC375_LK
#   CCU60 T13   every 250 us   EVADC group 0     CCU6_ADC_1_KIT_TC375_LK
#   TOM0 ch. 6  every 1 ms     CPU0, and EVADC group 1 through ADC_TRIG0[1] (table 241)
#   TOM2 ch. 3  every 1 ms     EVADC group 2 through ADC_TRIG4[2] (table 266)
# Each handler toggles a pin and counts. CPU0 waits in between.
    .equ IRQ_PRIO, 40
    .include "start.inc"
    .include "clock.inc"

    .equ CCU60,           0xF0002A00
    .equ GPT120,          0xF0001800
    .equ GTM_CLC,         0xF019FD00
    .equ GTM_ADCTRIG0,    0xF019FE40
    .equ GTM_ADCTRIG4,    0xF019FE60
    .equ GTM_CLS_CLK_CFG, 0xF01000B0
    .equ GTM_CMU_CLK_EN,  0xF0100300
    .equ TGC,             0xF0108030    # TOM0, channels 0 to 7
    .equ CH6,             0xF0108180
    .equ TGC2,            0xF0109030    # TOM2, channels 0 to 7
    .equ CH3,             0xF01090C0
    .equ EVADC,           0xF0020000
    .equ SRC_CCU60SR0,    0xF00382C0
    .equ SRC_GPT120T3,    0xF00382E8
    .equ SRC_GTMTOM03,    0xF0038E1C
    .equ SRC_VADCG0SR0,   0xF0038670
    .equ SRC_VADCG1SR0,   0xF0038680
    .equ SRC_VADCG2SR0,   0xF0038690
    .equ ENABLED,         1<<10

    .macro vector prio:req, handler:req
    .section .inttab_cpu0
    .org    \prio*32
    movh.a  %a14, hi:\handler
    lea     %a14, [%a14]lo:\handler
    ji      %a14
    .text
    .endm
    vector  41, gpt_isr
    vector  42, tom_isr
    vector  43, adc0_isr
    vector  44, adc1_isr
    vector  45, adc2_isr

# One converter group: 20 MHz, queue 0 with a trigger input, channel 0, result register 0.
    .macro group base:req, input:req
    reg_modify \base+0x80, 3, 0
    reg_modify \base+0x88, 0x1F00000, (7<<20)
    reg_modify \base+0x84, 0, (1<<24)
    reg_write \base+0xA0, 14
    reg_write \base+0x100, ((1<<15)|(2<<13)|(\input<<8)|(1<<23)) # XTWC, rising edge, GTWC
    reg_write \base+0x104, (1<<10)
    reg_modify \base+0x80, 0, 3
    ldi     d4, 1000
    call    stm_wait
    reg_write \base+0x280, (1<<31)      # RCR0.SRGEN: a result requests SR0
    reg_write \base+0x200, 0
    reg_write \base+0x104, 5            # ENGT, ENTR
    reg_write \base+0x110, ((1<<5)|(1<<7)) # channel 0, refill, external trigger
    .endm

    .globl  main
main:
    call    clock_init
    reg_write P00+IOCR0, 0x80808080
    reg_write P00+IOCR0+4, 0x8080
    endinit_off SCU_WDTCPU0
    reg_write CCU60, 0
    reg_write GPT120, 0
    reg_write GTM_CLC, 0
    reg_write EVADC, 0
    endinit_on SCU_WDTCPU0
    reg_write SRC_CCU60SR0,  (ENABLED|40)
    reg_write SRC_GPT120T3,  (ENABLED|41)
    reg_write SRC_GTMTOM03,  (ENABLED|42)
    reg_write SRC_VADCG0SR0, (ENABLED|43)
    reg_write SRC_VADCG1SR0, (ENABLED|44)
    reg_write SRC_VADCG2SR0, (ENABLED|45)

    endinit_off SCU_WDTS
    reg_modify EVADC+0x88, 0x70007, 0
    endinit_on SCU_WDTS
    group   EVADC+0x400, 0              # REQTRA is CCU60 SR3
    group   EVADC+0x800, 8              # REQTRI is ADC_TRIG0[1]
# The output that is not enabled yet is high. Selected later, it would give an edge.
    reg_write GTM_ADCTRIG4, (1<<8)      # SEL2 = 1: TOM2_3
    group   EVADC+0xC00, 6              # REQTRG is ADC_TRIG4[2]

# TOM0 channel 6: FXCLK1 = 200 MHz / 16 or half of it, period 1 ms, high for 250 us.
    reg_write GTM_CMU_CLK_EN, 0x00800000
    la      a15, GTM_CLS_CLK_CFG
    ld.w    %d0, [%a15]0
    and     %d0, %d0, 3
    ldi     d8, 12500
    mov     %d1, 6250
    eq      %d0, %d0, 2
    sel     %d8, %d0, %d1, %d8
    sh      %d9, %d8, -2
    reg_write CH6, ((1<<12)|(1<<11))    # FXCLK1, high for CM1 ticks
    la      a15, CH6
    st.w    [%a15]4, %d8                # SR0
    st.w    [%a15]8, %d9                # SR1
    reg_write CH6+0x28, 2               # pulse notify mode
    reg_write CH6+0x20, 1               # CCU0TC
    reg_write GTM_ADCTRIG0, (1<<4)      # SEL1 = 1: TOM0_6
# A forced update takes the clock, period and duty out of the shadow registers.
    reg_write TGC+0x08, ((2<<28)|(2<<12))   # FUPD_CTRL
    reg_write TGC, ((2<<28)|1)              # UPEN, HOST_TRIG
    reg_write TGC+0x44, (2<<12)         # ENDIS_STAT
    reg_write TGC+0x4C, (2<<12)         # OUTEN_STAT

# TOM2 channel 3 in the same way.
    reg_write CH3, ((1<<12)|(1<<11))
    la      a15, CH3
    st.w    [%a15]4, %d8
    st.w    [%a15]8, %d9
    reg_write TGC2+0x08, ((2<<22)|(2<<6))
    reg_write TGC2, ((2<<22)|1)
    reg_write TGC2+0x44, (2<<6)
    reg_write TGC2+0x4C, (2<<6)

# T12 and T13 at 100 MHz. INP: T12 to SR0, T13 to SR3.
    reg_write CCU60+0x24, 9999
    reg_write CCU60+0x54, 24999
    reg_modify CCU60+0xAC, ((3<<10)|(3<<12)), (3<<12)
    reg_modify CCU60+0xB0, 0, ((1<<7)|(1<<9))
    reg_write CCU60+0x78, ((1<<6)|(1<<14))
    reg_write CCU60+0x78, ((1<<1)|(1<<9))

# T3 counts down at 100 MHz / 16. T2 reloads it on each edge of T3OTL.
    reg_write GPT120+0x14, ((1<<11)|(1<<7)|2)
    reg_write GPT120+0x38, 1249
    reg_write GPT120+0x10, ((4<<3)|7)
    reg_write GPT120+0x34, 1249
    reg_modify GPT120+0x14, 0, (1<<6)
    enable
1:  wait
    j       1b

# Toggles P00.n and counts in word n.
    .macro handler name:req, pin:req
    .globl  \name
\name:
    svlcx
    pin_toggle P00, \pin
    la      a15, counts+4*\pin
    ld.w    %d0, [%a15]0
    addi    %d0, %d0, 1
    st.w    [%a15]0, %d0
    .endm
    .macro done
    rslcx
    rfe
    .endm

# The vector of start.inc has saved the lower context for this one.
    .globl  isr
isr:
    pin_toggle P00, 0
    la      a15, counts
    ld.w    %d0, [%a15]0
    addi    %d0, %d0, 1
    st.w    [%a15]0, %d0
    done
    handler gpt_isr, 1
    done
    handler tom_isr, 2
    done
    handler adc0_isr, 3
    la      a15, EVADC+0x700
    ld.w    %d0, [%a15]0
    la      a15, results
    st.w    [%a15]0, %d0
    done
    handler adc1_isr, 4
    la      a15, EVADC+0xB00
    ld.w    %d0, [%a15]0
    la      a15, results
    st.w    [%a15]4, %d0
    done
    handler adc2_isr, 5
    la      a15, EVADC+0xF00
    ld.w    %d0, [%a15]0
    la      a15, results
    st.w    [%a15]8, %d0
    done

    .section .bss
    .p2align 2
    .globl  counts, results
counts:  .space 24
results: .space 12
