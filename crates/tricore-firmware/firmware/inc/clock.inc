# PLL start as the iLLD does it for a 20 MHz crystal and 300 MHz (IfxScuCcu_init with the
# default configuration of the TC37x). The iLLD's timeouts are left out: a clock that never
# locks leaves the core in the loop that waits for it.
#
# Result: fPLL0 = 20 MHz * 30 / 2 = 300 MHz, fPLL1 = 320 MHz, fPLL2 = 200 MHz,
# fSTM = 300/3 = 100 MHz, fSPB = 100 MHz, fGTM = 200 MHz, fASCLINF = 200 MHz,
# fMCAN = 80 MHz, fADC = 160 MHz.

    .equ SMU_PLL_ALARMS, 0x1D   # IFXSCUCCU_SMUALARM_MASK

# A CCUCON register takes a write only while LCK, bit 31, is 0.
    .macro ccu_modify address:req, clear:req, set:req
    wait_bit \address, 31, 0
    reg_modify \address, \clear, \set
    wait_bit \address, 31, 0
    .endm

    .macro wait_dividers
    wait_bit SCU_SYSPLLSTAT, 5, 1
    wait_bit SCU_PERPLLSTAT, 5, 1
    wait_bit SCU_PERPLLSTAT, 4, 1
    .endm

# One step of IfxScuCcu_throttleSysPllClockInline, with at least 100 us to settle.
    .macro throttle k2div:req
    endinit_off SCU_WDTS
    wait_bit SCU_SYSPLLSTAT, 5, 1
    reg_modify SCU_SYSPLLCON1, 7, \k2div
    wait_bit SCU_SYSPLLSTAT, 5, 1
    endinit_on SCU_WDTS
    ldi     d4, 10000           # STM ticks
    call    stm_wait
    .endm

    .text
    .globl  clock_init
clock_init:
    endinit_off SCU_WDTS
# Run from the backup clock meanwhile: CLKSEL = 0, UP = 1.
    ccu_modify SCU_CCUCON0, 0x30000000, 0x40000000
    reg_write SMU_KEYS, 0xBC
    reg_modify SMU_AG8CF0, SMU_PLL_ALARMS, 0
    reg_modify (SMU_AG8CF0+4), SMU_PLL_ALARMS, 0
    reg_modify (SMU_AG8CF0+8), SMU_PLL_ALARMS, 0
    reg_write SMU_KEYS, 0
# Both PLLs into power down (PLLPWD = 0 means down), then the settings.
    reg_modify SCU_SYSPLLCON0, 0x10000, 0
    reg_modify SCU_PERPLLCON0, 0x10000, 0
    wait_bit SCU_SYSPLLSTAT, 1, 1
    wait_bit SCU_PERPLLSTAT, 1, 1
    reg_modify SCU_OSCCON, 0x1F0060, (5<<16)            # crystal, OSCVAL = 20 - 15
    reg_modify SCU_SYSPLLCON0, 0xC700FE00, ((1<<30)|(29<<9))   # fOSC0, P = 1, N = 30
    reg_modify SCU_PERPLLCON1, 0x700, 0x100
    reg_modify SCU_PERPLLCON0, 0x0700FE01, (31<<9)      # P = 1, N = 32, divide by 1.6
    reg_modify SCU_SYSPLLCON0, 0, 0x10000
    reg_modify SCU_PERPLLCON0, 0, 0x10000
    wait_bit SCU_SYSPLLSTAT, 1, 0
    wait_bit SCU_PERPLLSTAT, 1, 0
    wait_dividers
    reg_modify SCU_SYSPLLCON1, 7, 5                     # 100 MHz at first
    reg_modify SCU_PERPLLCON1, 0x707, 0x101
    wait_dividers
# Oscillator usable: PLLLV, bit 1, or PLLHV, bit 8.
    la      a15, SCU_OSCCON
    ldi     d14, 0x102
1:  ld.w    %d15, [%a15]0
    and     %d15, %d15, %d14
    jeq     %d15, 0, 1b
    reg_modify SCU_SYSPLLCON0, 0, 0x40000               # RESLD
    reg_modify SCU_PERPLLCON0, 0, 0x40000
    wait_bit SCU_SYSPLLSTAT, 2, 1
    wait_bit SCU_PERPLLSTAT, 2, 1
    wait_bit SCU_PERPLLSTAT, 4, 1
    reg_modify SCU_PERPLLCON1, 0x700, 0x100
    wait_bit SCU_PERPLLSTAT, 4, 1
    reg_write SMU_KEYS, 0xBC
    reg_write SMU_CMD, 5
    reg_write SMU_AG8, SMU_PLL_ALARMS
    reg_write SMU_KEYS, 0
    ccu_modify SCU_CCUCON0, 0x30000000, 0x50000000      # CLKSEL = 1: the PLLs
# IfxScuCcu_distributeClockInline. The sources of CCUCON1 and 2 are off while they change.
    ccu_modify SCU_CCUCON0, 0x0FFF0FFF, 0x07230113
    ccu_modify SCU_CCUCON1, 0x30300030, 0
    ccu_modify SCU_CCUCON1, 0x3F3F0FBF, 0x21110212
    ccu_modify SCU_CCUCON2, 0x3000, 0
    ccu_modify SCU_CCUCON2, 0x3F0F, 0x1201
    ccu_modify SCU_CCUCON5, 0xFF, 0x40000032
    reg_modify SCU_CCUCON6, 0x3F, 0
    reg_modify SCU_CCUCON7, 0x3F, 0
    .ifndef TC36X                       # it has no CPU2
    reg_modify SCU_CCUCON8, 0x3F, 0
    .endif
    endinit_on SCU_WDTS
# 150, 200 and 300 MHz. fSTM rises with it from 50 to 100 MHz, so the wait is 200 to 100 us.
    throttle 3
    throttle 2
    throttle 1
    ret
