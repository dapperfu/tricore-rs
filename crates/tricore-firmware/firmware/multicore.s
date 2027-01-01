# CPU0 starts CPU1, and CPU1 starts CPU2 100 us later, as the daisy chain of Ssw does.
# Each core toggles a pin of its own, timed by its own STM:
#   CPU0 P00.5 every 400 ms, CPU1 P00.6 every 200 ms, CPU2 P02.0 every 100 ms.
    .include "start.inc"

# IfxCpu_startCore: program counter, then BHALT (SYSCON bit 24) off.
    .macro start_core csfr:req, entry:req
    la      a15, \csfr+CPU_PC
    ldi     d15, \entry
    st.w    [%a15]0, %d15
    la      a15, \csfr+CPU_SYSCON
    ld.w    %d15, [%a15]0
    jz.t    %d15, 24, 1f
    insert  %d15, %d15, 0, 24, 1
    st.w    [%a15]0, %d15
1:
    .endm

# Clears the RAM from `begin` to `end`.
    .macro clear begin:req, end:req
    la      a15, \begin
    ldi     d1, \end
    mov     %d0, 0
1:  mov.d   %d2, %a15
    jge.u   %d2, %d1, 2f
    st.w    [%a15+]4, %d0
    j       1b
2:
    .endm

    .globl  main
main:
    clear   __bss_cpu1_start, __bss_cpu1_end
    clear   __bss_cpu2_start, __bss_cpu2_end
    dsync
    start_core CPU1_CSFR, _start_cpu1
    pin_high P00, 5
    pin_mode P00, 5, PC_PUSH_PULL
    la      a4, STM0
    la      a5, P00
    la      a6, toggles_cpu0
    ldi     d4, ((1<<5)|(1<<21))
    ldi     d5, 400
    j       blink

# a4 = STM, a5 = port, a6 = {toggles, core}, d4 = OMR value, d5 = ms. Does not return.
blink:
    mov.aa  %a12, %a4
    mov.aa  %a13, %a5
    mov.aa  %a14, %a6
    mov     %d8, %d4
    mov     %d9, %d5
    mfcr    %d0, $core_id
    st.w    [%a14]4, %d0
    call    stm_ticks_per_ms
    mul     %d9, %d9, %d2
    ld.w    %d10, [%a12]STM_TIM0
1:  ld.w    %d0, [%a12]STM_TIM0
    sub     %d0, %d0, %d10
    jlt.u   %d0, %d9, 1b
    add     %d10, %d10, %d9
    st.w    [%a13]OMR, %d8
    ld.w    %d0, [%a14]0
    addi    %d0, %d0, 1
    st.w    [%a14]0, %d0
    j       1b

    .section .bss
    .p2align 2
    .globl  toggles_cpu0, core_cpu0
toggles_cpu0: .space 4
core_cpu0:    .space 4

    .section .start_cpu1, "ax"
    .globl  _start_cpu1
_start_cpu1:
    la      a15, start_cpu1
    ji      %a15

    .section .traptab_cpu1, "ax"
trap_table_cpu1:
    trap_table
    .section .inttab_cpu1, "ax"
vector_table_cpu1:
    j       .

    .section .text_cpu1, "ax"
    .globl  start_cpu1
start_cpu1:
    init_core __USTACK1, __ISTACK1, CSA1, CSA1_END, SCU_WDTCPU1, trap_table_cpu1, vector_table_cpu1
    call    stm_ticks_per_ms
    mov     %d0, 10
    div.u   %e4, %d2, %d0       # 100 us
    call    stm_wait
    start_core CPU2_CSFR, _start_cpu2
    pin_high P00, 6
    pin_mode P00, 6, PC_PUSH_PULL
    la      a4, STM1
    la      a5, P00
    la      a6, toggles_cpu1
    ldi     d4, ((1<<6)|(1<<22))
    ldi     d5, 200
    j       blink

    .section .bss_cpu1, "aw", @nobits
    .p2align 2
    .globl  toggles_cpu1, core_cpu1
toggles_cpu1: .space 4
core_cpu1:    .space 4

    .section .start_cpu2, "ax"
    .globl  _start_cpu2
_start_cpu2:
    la      a15, start_cpu2
    ji      %a15

    .section .traptab_cpu2, "ax"
trap_table_cpu2:
    trap_table
    .section .inttab_cpu2, "ax"
vector_table_cpu2:
    j       .

    .section .text_cpu2, "ax"
    .globl  start_cpu2
start_cpu2:
    init_core __USTACK2, __ISTACK2, CSA2, CSA2_END, SCU_WDTCPU2, trap_table_cpu2, vector_table_cpu2
    pin_high P02, 0
    pin_mode P02, 0, PC_PUSH_PULL
    la      a4, STM2
    la      a5, P02
    la      a6, toggles_cpu2
    ldi     d4, ((1<<0)|(1<<16))
    ldi     d5, 100
    j       blink

    .section .bss_cpu2, "aw", @nobits
    .p2align 2
    .globl  toggles_cpu2, core_cpu2
toggles_cpu2: .space 4
core_cpu2:    .space 4
