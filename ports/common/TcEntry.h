/*
 * Entries of interrupts and system calls.
 *
 * Part of tricore-rs, see LICENSE.
 */
#ifndef TC_ENTRY_H
#define TC_ENTRY_H

#include "TcContext.h"

/* Writes the entry for an interrupt of CPU0 into the vector table of iLLD. The priority is a number or a
 * macro for one. `handler` and `dispatch` are functions that are not static.
 *
 * With TcEntry_dispatch the handler is a TcContext handler(TcContext stopped). It runs on the interrupt
 * stack with interrupts off, and returns the context to go on with. */
#define TC_ENTRY(handler, priority, dispatch) TC_ENTRY_(handler, priority, dispatch)
#define TC_ENTRY_(handler, priority, dispatch)                                                              \
    __asm__(".pushsection .intvec_tc0_" #priority ", \"ax\", @progbits\n"                                   \
            "    svlcx\n"                                                                                   \
            "    movh.a %a15, hi:" #handler "\n"                                                            \
            "    lea    %a15, [%a15] lo:" #handler "\n"                                                     \
            "    j      " #dispatch "\n"                                                                    \
            ".popsection\n")

void TcEntry_dispatch(void);

/* Supplied by a system that uses SYSCALL: executes the call with this number, like a handler of an
 * interrupt. The arguments of the caller are in its lower context. */
TcContext TcSystemCall_execute(TcContext caller, uint32_t number);

/* Gives SYSCALL to TcSystemCall_execute. The other traps stay with iLLD. */
void TcSystemCall_install(void);

/* SYSCALL with a constant number from 0 to 255. */
static inline __attribute__((always_inline)) void TcSystemCall(const uint32_t number)
{
    __asm__ volatile("syscall %0" ::"i"(number) : "memory");
}

#endif
