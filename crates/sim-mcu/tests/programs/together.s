# SCU_SYSCON.CCTRIG0 starts T12 of CCU60 and CCU61 at once, through input T12HRA of both.
# PWM at P02.0 and P00.1: 100 us, low for 75 us.
    .include "start.inc"
    .include "clock.inc"
    .equ CCU60,      0xF0002A00
    .equ CCU61,      0xF0002B00
    .equ SCU_SYSCON, 0xF003607C

    .macro pwm base:req
    reg_write \base+0x68, 1             # T12MSEL: compare mode of CC60
    reg_write \base+0x24, 9999
    reg_write \base+0x40, 7500          # CC60SR
    reg_write \base+0x80, 1             # MODCTR: CC60
    reg_write \base+0x78, (1<<6)        # TCTR4.T12STR: take the shadow values
    reg_write \base+0x74, (1<<8)        # TCTR2.T12RSEL: a rising edge of T12HR sets T12R
    .endm

    .globl  main
main:
    call    clock_init
    endinit_off SCU_WDTCPU0
    reg_write CCU60, 0
    reg_write CCU61, 0
    endinit_on SCU_WDTCPU0
    pwm     CCU60
    ldi     d4, 1234
    call    stm_wait
    pwm     CCU61
    pin_mode P02, 0, (PC_PUSH_PULL+0x38) # alternate output 7
    pin_mode P00, 1, (PC_PUSH_PULL+0x38)
    reg_write SCU_SYSCON, 1
    reg_write SCU_SYSCON, 0
1:  j       1b
