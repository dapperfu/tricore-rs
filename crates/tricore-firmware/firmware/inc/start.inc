# Startup of the three CPUs: what Ssw in the iLLD does between reset and main().
# A program defines main. With IRQ_PRIO it also defines isr, which gets the lower context
# saved and ends with rslcx, rfe. With OWN_TRAP_HANDLER it defines trap_handler.

    .include "regs.inc"
    .include "macros.inc"

# CDC counts, CDE = 1, GW = 1 (may write a0/a1/a8/a9), IO = 2 (supervisor), IS = 0
    .equ PSW_INIT, 0x980

# Free context list: link word = segment in 19:16, address bits 21:6 in 15:0. LCX names the
# third area from the end, so that a depletion trap still finds contexts
# (IfxCpu_initCSA, IfxSsw_initCSA).
    .macro init_csa begin:req, end:req
    la      a15, \begin
    ldi     d0, (\begin>>28<<16)|((\begin&0x3FFFC0)>>6)
    ldi     d1, ((\end-\begin)>>6)
    mtcr    $fcx, %d0
    add     %d2, %d0, %d1
    addi    %d2, %d2, -3
    mtcr    $lcx, %d2
    addi    %d1, %d1, -2
    mov.a   %a14, %d1
9992:
    addi    %d0, %d0, 1
    st.w    [%a15]0, %d0
    lea     %a15, [%a15]64
    loop    %a14, 9992b
    mov     %d0, 0
    st.w    [%a15]0, %d0
    dsync
    isync
    .endm

# Everything a core needs before it may call functions and take traps.
    .macro init_core ustack:req, istack:req, csa:req, csa_end:req, wdt:req, btv:req, biv:req
    dsync
    la      a10, \ustack
    mov.a   %a0, 0
    mov.a   %a1, 0
    mov.a   %a8, 0
    mov.a   %a9, 0
    mov.u   %d0, PSW_INIT
    mtcr    $psw, %d0
    isync
    init_csa \csa, \csa_end
    la      a4, \wdt
    call    wdt_disable
    endinit_off \wdt
    mov     %d0, 0
    mtcr    $pcon0, %d0         # caches on
    isync
    mtcr    $dcon0, %d0
    isync
    ldi     d0, \btv
    mtcr    $btv, %d0
    ldi     d0, \biv
    mtcr    $biv, %d0
    ldi     d0, \istack
    mtcr    $isp, %d0
    isync
    endinit_on \wdt
    .endm

# Eight trap entries. d15 holds the TIN; the upper context is already saved.
    .macro trap_table
    .set _class, 0
    .rept 8
    .p2align 5
    mov     %d14, _class
    movh.a  %a14, hi:trap_handler
    lea     %a14, [%a14]lo:trap_handler
    ji      %a14
    .set _class, _class+1
    .endr
    .endm

# The addresses must be known to the assembler for the CSA link arithmetic. layout.rs has
# the same values; the tests compare them.
# TC36X, from the command line, is for a device with 192 KB in CPU0 and CPU1.
    .ifdef TC36X
    .equ CSA0,     0x70029C00
    .equ CSA0_END, 0x7002BC00
    .equ CSA1,     0x60029C00
    .equ CSA1_END, 0x6002BC00
    .else
    .equ CSA0,     0x70039C00
    .equ CSA0_END, 0x7003BC00
    .equ CSA1,     0x60039C00
    .equ CSA1_END, 0x6003BC00
    .endif
    .equ CSA2,     0x50015C00
    .equ CSA2_END, 0x50017C00

    .section .start, "ax"
    .globl  _start
_start:
    la      a15, start_cpu0     # from the uncached to the cached alias of the flash
    ji      %a15

    .section .traptab_cpu0, "ax"
    .globl  trap_table_cpu0
trap_table_cpu0:
    trap_table

# Entry n of the vector table is at BIV + 32 n (BIV.VSS = 0).
    .section .inttab_cpu0, "ax"
    .globl  vector_table_cpu0
vector_table_cpu0:
    .ifdef IRQ_PRIO
    .org    IRQ_PRIO*32
    svlcx
    la      a14, isr
    ji      %a14
    .else
    j       .
    .endif

    .text
    .globl  start_cpu0
start_cpu0:
    init_core __USTACK0, __ISTACK0, CSA0, CSA0_END, SCU_WDTCPU0, trap_table_cpu0, vector_table_cpu0
    la      a4, SCU_WDTS
    call    wdt_disable

    la      a4, __data_load
    la      a5, __data_start
    ldi     d5, __data_end
1:  mov.d   %d0, %a5
    jge.u   %d0, %d5, 2f
    ld.w    %d1, [%a4+]4
    st.w    [%a5+]4, %d1
    j       1b
2:  la      a5, __bss_start
    ldi     d5, __bss_end
    mov     %d1, 0
3:  mov.d   %d0, %a5
    jge.u   %d0, %d5, 4f
    st.w    [%a5+]4, %d1
    j       3b
4:  call    main
    .globl  stop
stop:
    j       stop

# a4 = CON0 of a watchdog, d4 = new ENDINIT. IfxScuWdt_clearCpuEndinit and siblings: the
# password reads back with bits 7:2 inverted; a locked register first takes a password access
# with LCK = 0 and ENDINIT = 1, then the modify access with LCK = 1.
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

# a4 = CON0 of a watchdog. IfxScuWdt_disableCpuWatchdog: CON1.DR, bit 3, under ENDINIT.
    .globl  wdt_disable
wdt_disable:
    mov.aa  %a12, %a4
    mov     %d4, 0
    call    wdt_endinit
    ld.w    %d0, [%a12]4
    or      %d0, %d0, 8
    st.w    [%a12]4, %d0
    mov.aa  %a4, %a12
    mov     %d4, 1
    call    wdt_endinit
    ret

# d2 = STM ticks per millisecond, from the clock registers (IfxScuCcu_getStmFrequency).
    .globl  stm_ticks_per_ms
stm_ticks_per_ms:
    la      a15, SCU_CCUCON0
    ld.w    %d8, [%a15]0
    ldi     d9, BACKUP_KHZ
    extr.u  %d0, %d8, 28, 2     # CLKSEL
    jeq     %d0, 0, 1f
    la      a15, SCU_SYSPLLCON0
    ld.w    %d0, [%a15]0
    extr.u  %d1, %d0, 9, 7      # NDIV
    addi    %d1, %d1, 1
    ldi     d9, XTAL_KHZ
    mul     %d9, %d9, %d1
    extr.u  %d1, %d0, 24, 3     # PDIV
    addi    %d1, %d1, 1
    div.u   %e10, %d9, %d1
    la      a15, SCU_SYSPLLCON1
    ld.w    %d1, [%a15]0
    and     %d1, %d1, 7         # K2DIV
    addi    %d1, %d1, 1
    div.u   %e10, %d10, %d1
    mov     %d9, %d10
1:  and     %d8, %d8, 15        # STMDIV
    div.u   %e2, %d9, %d8
    ret

# Wait d4 ticks of STM0.
    .globl  stm_wait
stm_wait:
    la      a15, STM0
    ld.w    %d0, [%a15]STM_TIM0
1:  ld.w    %d1, [%a15]STM_TIM0
    sub     %d1, %d1, %d0
    jlt.u   %d1, %d4, 1b
    ret

# An unexpected trap stays visible in RAM and stops the core.
    .ifndef OWN_TRAP_HANDLER
trap_handler:
    la      a15, trap_class
    st.w    [%a15]0, %d14
    st.w    [%a15]4, %d15
    st.a    [%a15]8, %a11
1:  j       1b
    .section .data
    .p2align 2
    .globl  trap_class, trap_tin, trap_pc
trap_class: .word 0xFFFFFFFF    # no trap so far
trap_tin:   .word 0
trap_pc:    .word 0
    .text
    .endif
