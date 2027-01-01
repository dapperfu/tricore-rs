# Potentiometer on AN0 (EVADC group 0, channel 0), converted without pause. 12 bits, 3.3 V:
#   below 0x555 (1.1 V)  LED1 lit;  above 0xAAA (2.2 V)  LED2 lit;  between: both.
# Sequence of IfxEvadc_Adc_initModule / initGroup / initChannel with queue 0, thresholds of
# ADC_Single_Channel_1_KIT_TC375_LK.
    .include "start.inc"
    .include "clock.inc"

    .equ ADC_CLC,      0xF0020000
    .equ ADC_GLOBCFG,  0xF0020080
    .equ ADC_ACCPROT0, 0xF0020088
    .equ G0_ARBCFG,    0xF0020480
    .equ G0_ARBPR,     0xF0020484
    .equ G0_ANCFG,     0xF0020488
    .equ G0_ICLASS0,   0xF00204A0
    .equ G0_Q0_QCTRL,  0xF0020500
    .equ G0_Q0_QMR,    0xF0020504
    .equ G0_Q0_QINR,   0xF0020510
    .equ G0_CHCTR0,    0xF0020600
    .equ G0_RCR0,      0xF0020680
    .equ G0_RES0,      0xF0020700
    .equ LOW_LIMIT,    0x555
    .equ HIGH_LIMIT,   0xAAA

    .globl  main
main:
    pin_high P00, LED1_PIN
    pin_high P00, LED2_PIN
    pin_mode P00, LED1_PIN, PC_PUSH_PULL
    pin_mode P00, LED2_PIN, PC_PUSH_PULL
    call    clock_init
    endinit_off SCU_WDTCPU0
    reg_write ADC_CLC, 0
    ld.w    %d15, [%a15]0
    endinit_on SCU_WDTCPU0

# ACCPROT0 is a safety register: APC0 (bit 0) guards channel control, API0 (bit 16) the
# group setup.
    endinit_off SCU_WDTS
    reg_modify ADC_ACCPROT0, 0x10001, 0
    endinit_on SCU_WDTS
    reg_modify G0_ARBCFG, 3, 0              # converter off during the setup
    reg_modify G0_ANCFG, 0x1F00000, (7<<20) # fADCI = 160 MHz / 8 = 20 MHz
    reg_modify G0_ARBPR, 0, (1<<24)         # queue 0 takes part in the arbitration
    reg_write G0_ICLASS0, 14                # sample for 2 + 14 clocks, standard conversion
    reg_write G0_Q0_QCTRL, (1<<23)          # no gate, no trigger input
    reg_write G0_Q0_QMR, (1<<10)            # flush
    reg_modify G0_ARBCFG, 0, 3              # normal operation
    ldi     d4, 1000                        # 10 us for the converter to wake up
    call    stm_wait
    reg_write G0_CHCTR0, 0                  # class 0, result register 0, RESPOS 0: right aligned
    reg_write G0_RCR0, 0
    endinit_off SCU_WDTS
    reg_modify ADC_ACCPROT0, 0, 0x10001
    endinit_on SCU_WDTS
    reg_write G0_Q0_QMR, 1                  # ENGT: convert whatever is in the queue
    reg_write G0_Q0_QINR, (1<<5)            # channel 0, refill: convert again and again
    reg_write G0_Q0_QMR, ((1<<9)|1)         # TREV: start

    la      a12, G0_RES0
    la      a13, adc_result
    la      a14, P00+OMR
sample:
    ld.w    %d8, [%a12]0
    jz.t    %d8, 31, sample                 # VF: a new result, cleared by the read
    extr.u  %d8, %d8, 0, 16
    st.w    [%a13]0, %d8
    ld.w    %d0, [%a13]4
    addi    %d0, %d0, 1
    st.w    [%a13]4, %d0
# One OMR write for both LEDs: low is lit.
    ldi     d1, ((1<<(LED1_PIN+16))|(1<<(LED2_PIN+16)))
    ldi     d2, HIGH_LIMIT
    jge.u   %d2, %d8, 1f
    ldi     d1, ((1<<LED1_PIN)|(1<<(LED2_PIN+16)))
1:  ldi     d2, LOW_LIMIT
    jge.u   %d8, %d2, 2f
    ldi     d1, ((1<<(LED1_PIN+16))|(1<<LED2_PIN))
2:  st.w    [%a14]0, %d1
    j       sample

    .section .bss
    .p2align 2
    .globl  adc_result, adc_samples
adc_result:  .space 4
adc_samples: .space 4
