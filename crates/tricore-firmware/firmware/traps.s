# Provokes twelve traps in turn. The handler logs class, TIN and return address (A11), then
# continues behind the cause. LED1 lights at the end. README.md lists the expected log.
# Classes and TINs: IfxCpu_Trap.h. The architecture manual is not available locally.
    .equ OWN_TRAP_HANDLER, 1
    .include "start.inc"

# PSW: supervisor, global registers writable, call depth not counted (CDC = 0x7F)
    .equ PSW_PLAIN,     0x9FF
    .equ PSW_NO_GLOBAL, 0x8FF           # GW = 0
    .equ PSW_USER,      0x1FF           # IO = 0
    .equ PSW_DEPTH_0,   0x980           # counter of 6 bits at 0
    .equ PSW_DEPTH_MAX, 0x9BF           # and at 63
    .equ RESERVED,      0xB8002000      # no memory here: TC37x user manual, memory map

    .macro set_psw value:req
    ldi     d8, \value
    mtcr    $psw, %d8
    isync
    .endm

# The handler continues at the label `9` after the cause.
    .macro arm
    la      a12, 9f
    la      a15, trap_resume
    st.a    [%a15]0, %a12
    .endm

# Ends one provocation: getting here without a trap is a failure.
    .macro caught
    j       missed
9:
    .endm

    .globl  main
main:
    pin_high P00, LED1_PIN
    pin_mode P00, LED1_PIN, PC_PUSH_PULL
    set_psw PSW_PLAIN

    arm                                 # 1: global register write, class 1 TIN 7
    set_psw PSW_NO_GLOBAL
    .globl  cause_grwp
cause_grwp:
    mov.a   %a0, 0
    caught

    arm                                 # 2: privilege, class 1 TIN 1
    set_psw PSW_USER
    .globl  cause_priv
cause_priv:
    mtcr    $psw, %d8
    caught

    arm                                 # 3: odd address, class 2 TIN 4
    la      a12, trap_log+1
    .globl  cause_aln
cause_aln:
    ld.w    %d0, [%a12]0
    caught

    arm                                 # 4: illegal opcode, class 2 TIN 1
    .globl  cause_iopc
cause_iopc:
    .word   0x0FC0000D                  # major opcode 0x0D without such a function
    caught

    arm                                 # 5: overflow, class 5 TIN 1
    ldi     d8, 0x7FFFFFFF
    addi    %d8, %d8, 1
    .globl  cause_ovf
cause_ovf:
    trapv
    caught

    arm                                 # 6: sticky overflow, class 5 TIN 2
    ldi     d8, 0x7FFFFFFF
    addi    %d8, %d8, 1
    addi    %d8, %d8, 1                 # clears V, leaves SV
    trapv
    .globl  cause_sovf
cause_sovf:
    trapsv
    caught

    arm                                 # 7: system call, class 6, TIN = operand
    .globl  cause_sys
cause_sys:
    syscall 5
    caught

    arm                                 # 8: load from nowhere, class 4 TIN 2
    la      a12, RESERVED
    .globl  cause_dse
cause_dse:
    ld.w    %d0, [%a12]0
    dsync
    caught

    arm                                 # 9: store to nowhere, class 4 TIN 3, asynchronous
    la      a12, RESERVED
    .globl  cause_dae
cause_dae:
    st.w    [%a12]0, %d0
    dsync
    .rept 8
    nop
    .endr
    caught

    arm                                 # 10: return at call depth 0, class 3 TIN 3
    set_psw PSW_DEPTH_0
    .globl  cause_cdu
cause_cdu:
    ret
    caught

    arm                                 # 11: call at the greatest depth, class 3 TIN 2
    set_psw PSW_DEPTH_MAX
    .globl  cause_cdo
cause_cdo:
    call    missed
    caught

# Last, because main has no caller to return to afterwards.
    arm                                 # 12: return without a context, class 3 TIN 5
    mov     %d8, 0
    dsync
    mtcr    $pcxi, %d8
    isync
    .globl  cause_csu
cause_csu:
    ret
    caught

    la      a15, traps_done
    mov     %d0, 1
    st.w    [%a15]0, %d0
    pin_low P00, LED1_PIN
    j       stop

# The number of the cause that did not trap goes to trap_missed.
missed:
    la      a15, trap_count
    ld.w    %d0, [%a15]0
    addi    %d0, %d0, 1
    la      a15, trap_missed
    st.w    [%a15]0, %d0
    j       stop

# d14 = class, d15 = TIN, a11 = return address. Only registers of the saved upper context
# are used. The saved PSW, second word of that context, goes back to PSW_PLAIN.
trap_handler:
    dsync
    mfcr    %d13, $pcxi
    extr.u  %d12, %d13, 16, 4
    sh      %d12, %d12, 28
    extr.u  %d11, %d13, 0, 16
    sh      %d11, %d11, 6
    or      %d12, %d12, %d11
    mov.a   %a15, %d12
    ldi     d11, PSW_PLAIN
    st.w    [%a15]4, %d11

    la      a15, trap_count
    ld.w    %d12, [%a15]0
    addi    %d11, %d12, 1
    st.w    [%a15]0, %d11
    mul     %d12, %d12, 12
    mov.a   %a14, %d12
    la      a15, trap_log
    add.a   %a15, %a15, %a14
    st.w    [%a15]0, %d14
    st.w    [%a15]4, %d15
    st.a    [%a15]8, %a11
    la      a15, trap_resume
    ld.a    %a11, [%a15]0
    dsync
    rfe

    .section .bss
    .p2align 2
    .globl  trap_log, trap_count, trap_missed, trap_resume, traps_done
trap_log:    .space 12*16               # {class, TIN, return address} in order
trap_count:  .space 4
trap_missed: .space 4
trap_resume: .space 4
traps_done:  .space 4
