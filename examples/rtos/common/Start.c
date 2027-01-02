/*
 * The start of CPU0 for an example with an operating system.
 *
 * Part of tricore-rs, see LICENSE.
 *
 * Requirements: None
 * Plans: 59@plans/20270101_190157_rtos-switch-pwm-xcp.md
 */
#include "Start.h"
#include "IfxCpu.h"
#include "IfxScuWdt.h"

/* CPU1 and CPU2 wait for it. */
IFX_ALIGN(4) IfxCpu_syncEvent cpuSyncEvent = 0;

void Start_cpu0(void)
{
    IfxScuWdt_disableCpuWatchdog(IfxScuWdt_getCpuWatchdogPassword());
    IfxScuWdt_disableSafetyWatchdog(IfxScuWdt_getSafetyWatchdogPassword());
    IfxCpu_emitEvent(&cpuSyncEvent);
    IfxCpu_waitEvent(&cpuSyncEvent, 1);
}
