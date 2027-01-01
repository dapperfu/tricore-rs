/*
 * CPU1 toggles LED2 every 50 ms.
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
#if IFXCPU_NUM_MODULES > 1

extern IfxCpu_syncEvent cpuSyncEvent;

#define PIN            6 /* LED2, P00.6 */
#define HALF_PERIOD_MS 50

IFX_INTERRUPT(onTimer1, 1, BLINK_PRIORITY)
{
    Blink_onTimer(&MODULE_STM1, PIN);
}

void core1_main(void)
{
    IfxScuWdt_disableCpuWatchdog(IfxScuWdt_getCpuWatchdogPassword());
    IfxCpu_emitEvent(&cpuSyncEvent);
    IfxCpu_waitEvent(&cpuSyncEvent, 1);

    Blink_run(&MODULE_STM1, PIN, HALF_PERIOD_MS);
}

#endif
