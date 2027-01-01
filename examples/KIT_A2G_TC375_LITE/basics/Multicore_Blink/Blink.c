/*
 * The work of each CPU: toggle its pin with its timer, and count under the lock.
 *
 * Part of tricore-rs, see LICENSE.
 *
 * Requirements: None
 * Plans: 37@plans/20270101_134256_tc375-lite-kit-examples.md
 */
#include "Blink.h"
#include "IfxPort.h"

#define PORT (&MODULE_P00)

volatile uint32 totalToggles;
volatile uint32 toggles[3];

static IfxCpu_mutexLock lock;
static uint32           periods[3];

static void count(void)
{
    ++toggles[IfxCpu_getCoreIndex()];

    /* Without the lock, two CPUs could read the same total, and one change would be lost. */
    while (!IfxCpu_acquireMutex(&lock))
    {}
    ++totalToggles;
    __dsync();
    IfxCpu_releaseMutex(&lock);
}

void Blink_onTimer(Ifx_STM *stm, uint8 pin)
{
    IfxStm_clearCompareFlag(stm, IfxStm_Comparator_0);
    IfxStm_increaseCompare(stm, IfxStm_Comparator_0, periods[IfxCpu_getCoreIndex()]);
    IfxPort_togglePin(PORT, pin);
    count();
}

void Blink_run(Ifx_STM *stm, uint8 pin, uint32 halfPeriodMs)
{
    uint32               cpu    = IfxCpu_getCoreIndex();
    uint32               period = (uint32)IfxStm_getTicksFromMilliseconds(stm, halfPeriodMs);
    IfxStm_CompareConfig config;

    IfxPort_setPinHigh(PORT, pin);
    IfxPort_setPinModeOutput(PORT, pin, IfxPort_OutputMode_pushPull, IfxPort_OutputIdx_general);

    periods[cpu] = period;
    IfxStm_initCompareConfig(&config);
    config.comparator      = IfxStm_Comparator_0;
    config.ticks           = period;
    config.triggerPriority = BLINK_PRIORITY;
    config.typeOfService   = (IfxSrc_Tos)IfxCpu_Irq_getTos(cpu);
    IfxStm_initCompare(stm, &config);
    IfxCpu_enableInterrupts();

    while (1)
    {
        __asm__ volatile("wait");
    }
}
