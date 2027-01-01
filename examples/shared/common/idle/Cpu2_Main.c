/*
 * CPU2 has nothing to do in this example: it starts, tells the others and sleeps.
 *
 * Part of tricore-rs, see LICENSE.
 *
 * Requirements: None
 * Plans: 54@plans/20270101_134256_tc375-lite-kit-examples.md
 */
#include "IfxCpu.h"
#include "IfxScuWdt.h"

extern IfxCpu_syncEvent cpuSyncEvent;

void core2_main(void)
{
    IfxScuWdt_disableCpuWatchdog(IfxScuWdt_getCpuWatchdogPassword());
    IfxCpu_emitEvent(&cpuSyncEvent);
    IfxCpu_waitEvent(&cpuSyncEvent, 1);

    while (1)
    {
        __asm__ volatile("wait");
    }
}
