/*
 * Make and free the context of a task.
 *
 * Part of tricore-rs, see LICENSE.
 *
 * Purpose: Share between the systems what depends on the context save areas of the CPU.
 * Assumptions: FCX and the areas belong to the CPU that calls. Each task is freed once.
 * Constraints: Between reading and writing FCX there is no call, because a call takes an area too.
 * Requirements: None
 * Plans: 43@plans/20270101_184050_rtos-ports-and-xcp-blink.md
 */
#include "TcContext.h"
#include <string.h>
#include "IfxCpu.h"

#define AREA_BYTES 64
#define LINK_MASK  0x000FFFFFu
#define LINK_UPPER (1u << 20)

/* Supervisor mode, interrupt stack not in use, writing A0, A1, A8 and A9 allowed, calls counted from 0.
 * The startup code of iLLD runs with the same value. */
#define START_PSW 0x00000980u

TcContext TcContext_create(void *stackTop, void *entry, const void *first, const void *second)
{
    boolean   enabled = IfxCpu_disableInterrupts();
    uint32_t  lowerLink, upperLink;
    uint32_t *lower, *upper;

    __dsync();
    lowerLink = __mfcr(CPU_FCX) & LINK_MASK;
    upperLink = lowerLink ? TcContext_area(lowerLink)[0] & LINK_MASK : 0;
    while (upperLink == 0)
    {
        /* No areas left. Using them up ends in the trap for this. */
        __asm__ volatile("svlcx");
    }
    lower = TcContext_area(lowerLink);
    upper = TcContext_area(upperLink);
    __mtcr(CPU_FCX, upper[0]);
    __isync();
    IfxCpu_restoreInterrupts(enabled);

    memset(upper, 0, AREA_BYTES);
    upper[TcUpper_psw] = START_PSW;
    upper[TcUpper_sp]  = (uint32_t)stackTop & ~7u;

    memset(lower, 0, AREA_BYTES);
    lower[0]              = upperLink | LINK_UPPER | TC_CONTEXT_PIE;
    lower[TcLower_pc]     = (uint32_t)entry;
    lower[TcLower_a4]     = (uint32_t)first;
    lower[TcLower_a4 + 1] = (uint32_t)second;
    __dsync();
    return lowerLink;
}

void TcContext_free(TcContext context)
{
    uint32_t *last = TcContext_area(context);
    boolean   enabled;

    if (context == 0)
    {
        return;
    }
    __dsync();
    while ((last[0] & LINK_MASK) != 0)
    {
        /* The CPU expects nothing but the address in a free area. */
        last[0] &= LINK_MASK;
        last = TcContext_area(last[0]);
    }

    enabled = IfxCpu_disableInterrupts();
    __dsync();
    last[0] = __mfcr(CPU_FCX);
    __dsync();
    __mtcr(CPU_FCX, context & LINK_MASK);
    __isync();
    IfxCpu_restoreInterrupts(enabled);
}
