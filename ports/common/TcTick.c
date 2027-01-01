/*
 * The tick of a system: compare 0 of STM0.
 *
 * Part of tricore-rs, see LICENSE.
 *
 * Purpose: Share the only peripheral that the ports need.
 * Requirements: None
 * Plans: 43@plans/20270101_184050_rtos-ports-and-xcp-blink.md
 */
#include "TcTick.h"
#include "IfxStm.h"

static uint32 period;

void TcTick_start(uint32_t frequency)
{
    IfxStm_CompareConfig config;

    period = (uint32)(IfxStm_getFrequency(&MODULE_STM0) / (float32)frequency);
    IfxStm_initCompareConfig(&config);
    config.comparator      = IfxStm_Comparator_0;
    config.triggerPriority = TC_TICK_PRIORITY;
    config.typeOfService   = IfxSrc_Tos_cpu0;
    config.ticks           = period;
    IfxStm_initCompare(&MODULE_STM0, &config);
}

void TcTick_acknowledge(void)
{
    IfxStm_clearCompareFlag(&MODULE_STM0, IfxStm_Comparator_0);
    IfxStm_increaseCompare(&MODULE_STM0, IfxStm_Comparator_0, period);
}

uint32_t TcTick_counter(void)
{
    return IfxStm_getLower(&MODULE_STM0);
}
