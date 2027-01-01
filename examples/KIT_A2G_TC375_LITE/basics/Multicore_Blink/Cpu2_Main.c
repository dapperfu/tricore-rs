/*
 * CPU2 toggles P00.8 at X2.9 every 20 ms.
 *
 * Part of tricore-rs, see LICENSE.
 *
 * Requirements: None
 * Plans: 37@plans/20270101_134256_tc375-lite-kit-examples.md
 * Plans: 34@plans/20270101_181748_examples-per-board-build.md
 */
#include "Blink.h"
#include "IfxScuWdt.h"

/* The TC334 has one CPU, and no timer for another. */
#if IFXCPU_NUM_MODULES > 2

extern IfxCpu_syncEvent cpuSyncEvent;

#define PIN            8 /* P00.8 */
#define HALF_PERIOD_MS 20

IFX_INTERRUPT(onTimer2, 2, BLINK_PRIORITY)
{
    Blink_onTimer(&MODULE_STM2, PIN);
}

void core2_main(void)
{
    IfxScuWdt_disableCpuWatchdog(IfxScuWdt_getCpuWatchdogPassword());
    IfxCpu_emitEvent(&cpuSyncEvent);
    IfxCpu_waitEvent(&cpuSyncEvent, 1);

    Blink_run(&MODULE_STM2, PIN, HALF_PERIOD_MS);
}

#endif
