# Enables the emergency stop from P21.2, active low. When it has come, CPU0 reads an address of
# the SCU without a register, which is an error on the peripheral bus and a trap.
    .include "start.inc"
    .equ SCU_EMSR, 0xF00360FC
    .equ NOTHING,  0xF0036054

    .globl  main
main:
    endinit_off SCU_WDTS
    reg_write SCU_EMSR, 0xD             # PSEL, ENON, POL
    endinit_on SCU_WDTS
    wait_bit SCU_EMSR, 16, 1
    la      a15, NOTHING
    ld.w    %d0, [%a15]0
    dsync
    j       .
