/*
 * GPT12 toggles LED1 every 100 ms. T3 counts down, and T2 loads it again without the CPU.
 *
 * The interrupt does not set the timer, so its delay does not add up.
 *
 * Part of tricore-rs, see LICENSE.
 *
 * Requirements: None
 * Plans: 42@plans/20270101_134256_tc375-lite-kit-examples.md
 */
#include "IfxCpu_Irq.h"
#include "IfxGpt12.h"
#include "Kit.h"

#define TIMER_PRIORITY 10
#define INTERVAL_MS    100

/* Clock of the GPT12 divided by both prescalers, 16 and 64. */
#define PRESCALER (16 * 64)

/* For the debugger and the SIL test. */
volatile uint32 timerInterrupts;

IFX_INTERRUPT(onTimer, 0, TIMER_PRIORITY)
{
    Kit_toggleLed(Kit_Led_1);
    ++timerInterrupts;
}

static void initTimer(void)
{
    Ifx_GPT12             *gpt12 = &MODULE_GPT120;
    volatile Ifx_SRC_SRCR *source;
    uint16                 reload;

    IfxGpt12_enableModule(gpt12);
    reload = (uint16)(IfxGpt12_getModuleFrequency(gpt12) * INTERVAL_MS / 1000 / PRESCALER + 0.5f);

    IfxGpt12_setGpt1BlockPrescaler(gpt12, IfxGpt12_Gpt1BlockPrescaler_16);
    IfxGpt12_T3_setMode(gpt12, IfxGpt12_Mode_timer);
    IfxGpt12_T3_setTimerDirection(gpt12, IfxGpt12_TimerDirection_down);
    IfxGpt12_T3_setTimerPrescaler(gpt12, IfxGpt12_TimerInputPrescaler_64);
    IfxGpt12_T3_setTimerValue(gpt12, reload);

    /* T2 copies its value into T3 at each underflow of T3. */
    IfxGpt12_T2_setMode(gpt12, IfxGpt12_Mode_reload);
    IfxGpt12_T2_setReloadInputMode(gpt12, IfxGpt12_ReloadInputMode_bothEdgesTxOTL);
    IfxGpt12_T2_setTimerValue(gpt12, reload);

    source = IfxGpt12_T3_getSrc(gpt12);
    IfxSrc_init(source, IfxSrc_Tos_cpu0, TIMER_PRIORITY);
    IfxSrc_enable(source);
    IfxGpt12_T3_run(gpt12, IfxGpt12_TimerRun_start);
}

void core0_main(void)
{
    Kit_init();
    initTimer();

    while (1)
    {
        Kit_waitTick();
    }
}
