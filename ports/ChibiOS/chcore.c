/*
 * ChibiOS/RT on the AURIX TC3xx, with GCC and iLLD.
 *
 * Part of tricore-rs, see LICENSE.
 *
 * Purpose: The part of ChibiOS that depends on the CPU.
 * Rationale: ChibiOS switches threads with a function call. So a switch here needs no trap: it is a call
 * that returns in another list of context areas.
 * Requirements: None
 * Plans: 45@plans/20270101_184050_rtos-ports-and-xcp-blink.md
 */
#include "ch.h"
#include "TcTick.h"

/* void _port_switch(to: A4, from: A5, ended: D4)
 * The call has saved the upper context, and SVLCX saves the lower one with the return address. */
__asm__(".pushsection .text._port_switch, \"ax\", @progbits\n"
        ".global _port_switch\n"
        ".type   _port_switch, @function\n"
        "_port_switch:\n"
        "    svlcx\n"
        "    mfcr  %d15, $pcxi\n"
        "    st.w  [%a5], %d15\n"
        "    ld.w  %d0, [%a4]\n"
        "    dsync\n"
        "    mtcr  $pcxi, %d0\n"
        "    isync\n"
        "    jz    %d4, 1f\n"
        "    mov   %d4, %d15\n"
        "    call  TcContext_free\n"
        "1:  rslcx\n"
        "    ret\n"
        ".size _port_switch, . - _port_switch\n"
        ".popsection\n");

/* Every interrupt comes here with its handler in A15, on the interrupt stack. When another thread has to
 * run, the stopped thread calls the scheduler itself: on its own stack, with the interrupt finished. It
 * goes on here when it runs again. */
__asm__(".pushsection .text._port_irq_entry, \"ax\", @progbits\n"
        ".global _port_irq_entry\n"
        ".type   _port_irq_entry, @function\n"
        "_port_irq_entry:\n"
        "    calli  %a15\n"
        "    mfcr   %d4, $pcxi\n"
        "    call   _port_irq_leave\n"
        "    jz     %d2, 1f\n"
        "    mov.a  %sp, %d2\n"
        "    mfcr   %d15, $psw\n"
        "    insert %d15, %d15, 0, 9, 1\n" /* IS: not on the interrupt stack */
        "    mtcr   $psw, %d15\n"
        "    isync\n"
        "    mfcr   %d15, $icr\n"
        "    insert %d15, %d15, 0, 0, 8\n" /* CCPN: no interrupt is active */
        "    mtcr   $icr, %d15\n"
        "    isync\n"
        "    call   _port_preempt\n"
        "1:  rslcx\n"
        "    rfe\n"
        ".size _port_irq_entry, . - _port_irq_entry\n"
        ".popsection\n");

/* Stack pointer of the stopped thread when it has to make room for another one, or 0. */
CC_USED uint32_t _port_irq_leave(TcContext stopped)
{
    return chSchIsPreemptionRequired() ? TcContext_upper(stopped)[TcUpper_sp] : 0U;
}

CC_USED void _port_preempt(void)
{
#if CH_DBG_SYSTEM_STATE_CHECK == TRUE
    __dbg_check_lock();
#endif
    chSchDoPreemption();
#if CH_DBG_SYSTEM_STATE_CHECK == TRUE
    __dbg_check_unlock();
#endif
}

void _port_thread_start(void (*function)(void *), void *argument)
{
    chSysUnlock();
    function(argument);
    chThdExit(MSG_OK);
}

port_rtcnt_t port_rt_get_counter_value(void)
{
    return TcTick_counter();
}

PORT_IRQ_VECTOR(onSystemTick, TC_TICK_PRIORITY);
CC_USED CH_IRQ_HANDLER(onSystemTick)
{
    CH_IRQ_PROLOGUE();
    TcTick_acknowledge();
    chSysLockFromISR();
    chSysTimerHandlerI();
    chSysUnlockFromISR();
    CH_IRQ_EPILOGUE();
}

void port_start_tick(void)
{
    TcTick_start(CH_CFG_ST_FREQUENCY);
}
