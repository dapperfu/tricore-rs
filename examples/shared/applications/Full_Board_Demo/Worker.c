/*
 * The cycle of CPU1 and CPU2, each with its own system timer.
 *
 * Part of tricore-rs, see LICENSE.
 *
 * Requirements: None
 * Plans: 34@plans/20270101_150600_full-board-demo.md
 * Plans: 40@plans/20270101_180222_tc334-lite-kit-sil.md
 */
#include "Demo.h"
#include "IfxScuWdt.h"

#if DEMO_HAS_WORKERS

static uint32 cycleTicks(Ifx_STM *stm)
{
    return (uint32)IfxStm_getTicksFromMilliseconds(stm, DEMO_CYCLE_MS);
}

void Demo_nextCycle(Ifx_STM *stm)
{
    IfxStm_clearCompareFlag(stm, IfxStm_Comparator_0);
    IfxStm_increaseCompare(stm, IfxStm_Comparator_0, cycleTicks(stm));
}

void Demo_runWorker(Ifx_STM *stm)
{
    IfxStm_CompareConfig config;

    IfxScuWdt_disableCpuWatchdog(IfxScuWdt_getCpuWatchdogPassword());
    IfxCpu_emitEvent(&cpuSyncEvent);
    IfxCpu_waitEvent(&cpuSyncEvent, 1);

    IfxStm_initCompareConfig(&config);
    config.comparator      = IfxStm_Comparator_0;
    config.ticks           = cycleTicks(stm);
    config.triggerPriority = DEMO_TIMER_PRIORITY;
    config.typeOfService   = (IfxSrc_Tos)IfxCpu_Irq_getTos(IfxCpu_getCoreIndex());
    IfxStm_initCompare(stm, &config);
    IfxCpu_enableInterrupts();

    while (1)
    {
        __asm__ volatile("wait");
    }
}

#endif
