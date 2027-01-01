/*
 * CPU0 toggles LED1 every 100 ms.
 *
 * It shares a counter with CPU1 (LED2, every 50 ms) and CPU2 (P00.8 at X2.9, every 20 ms).
 *
 * Part of tricore-rs, see LICENSE.
 *
 * Requirements: None
 * Plans: 37@plans/20270101_134256_tc375-lite-kit-examples.md
 */
#include "Blink.h"
#include "IfxScuWdt.h"

/* Each CPU sets its bit when it runs. */
IFX_ALIGN(4) IfxCpu_syncEvent cpuSyncEvent = 0;

#define PIN            5 /* LED1, P00.5 */
#define HALF_PERIOD_MS 100

IFX_INTERRUPT(onTimer0, 0, BLINK_PRIORITY)
{
    Blink_onTimer(&MODULE_STM0, PIN);
}

void core0_main(void)
{
    IfxScuWdt_disableCpuWatchdog(IfxScuWdt_getCpuWatchdogPassword());
    IfxScuWdt_disableSafetyWatchdog(IfxScuWdt_getSafetyWatchdogPassword());
    IfxCpu_emitEvent(&cpuSyncEvent);
    IfxCpu_waitEvent(&cpuSyncEvent, 1);

    Blink_run(&MODULE_STM0, PIN, HALF_PERIOD_MS);
}
