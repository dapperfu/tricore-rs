/*
 * CPU1 toggles LED2 every 50 ms.
 *
 * Part of tricore-rs, see LICENSE.
 *
 * Requirements: None
 * Plans: 37@plans/20270101_134256_tc375-lite-kit-examples.md
 */
#include "Blink.h"
#include "IfxScuWdt.h"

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
