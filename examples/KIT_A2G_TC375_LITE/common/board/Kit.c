/*
 * Start-up, LEDs, button and the 1 ms tick of KIT_A2G_TC375_LITE.
 *
 * Part of tricore-rs, see LICENSE.
 *
 * Requirements: None
 * Plans: 54@plans/20270101_134256_tc375-lite-kit-examples.md
 */
#include "Kit.h"
#include "IfxCpu.h"
#include "IfxCpu_Irq.h"
#include "IfxPort.h"
#include "IfxScuWdt.h"
#include "IfxStm.h"

/* The LEDs and the button connect to ground: low is on, and low is pressed. */
#define LED_PORT (&MODULE_P00)
#define BUTTON   (&MODULE_P00), 7

#define DEBOUNCE_MS 10

/* CPU1 and CPU2 wait for it. */
IFX_ALIGN(4) IfxCpu_syncEvent cpuSyncEvent = 0;

static volatile uint32 ticks;
static uint32          ticksPerMs;

IFX_INTERRUPT(onTick, 0, KIT_TICK_PRIORITY)
{
    IfxStm_clearCompareFlag(&MODULE_STM0, IfxStm_Comparator_0);
    IfxStm_increaseCompare(&MODULE_STM0, IfxStm_Comparator_0, ticksPerMs);
    ++ticks;
}

static void initLed(Kit_Led led)
{
    Kit_setLed(led, FALSE);
    IfxPort_setPinModeOutput(LED_PORT, led, IfxPort_OutputMode_pushPull, IfxPort_OutputIdx_general);
}

static void initTick(void)
{
    IfxStm_CompareConfig config;

    ticksPerMs = (uint32)IfxStm_getTicksFromMilliseconds(&MODULE_STM0, 1);
    IfxStm_initCompareConfig(&config);
    config.comparator      = IfxStm_Comparator_0;
    config.triggerPriority = KIT_TICK_PRIORITY;
    config.typeOfService   = IfxSrc_Tos_cpu0;
    config.ticks           = ticksPerMs;
    IfxStm_initCompare(&MODULE_STM0, &config);
}

void Kit_init(void)
{
    IfxScuWdt_disableCpuWatchdog(IfxScuWdt_getCpuWatchdogPassword());
    IfxScuWdt_disableSafetyWatchdog(IfxScuWdt_getSafetyWatchdogPassword());
    IfxCpu_emitEvent(&cpuSyncEvent);
    IfxCpu_waitEvent(&cpuSyncEvent, 1);

    initLed(Kit_Led_1);
    initLed(Kit_Led_2);
    IfxPort_setPinModeInput(BUTTON, IfxPort_InputMode_pullUp);
    initTick();
    IfxCpu_enableInterrupts();
}

void Kit_setLed(Kit_Led led, boolean on)
{
    IfxPort_setPinState(LED_PORT, led, on ? IfxPort_State_low : IfxPort_State_high);
}

void Kit_toggleLed(Kit_Led led)
{
    IfxPort_togglePin(LED_PORT, led);
}

boolean Kit_isLedOn(Kit_Led led)
{
    return (LED_PORT->OUT.U & (1u << led)) == 0;
}

boolean Kit_isButtonDown(void)
{
    return !IfxPort_getPinState(BUTTON);
}

boolean Kit_wasButtonPressed(void)
{
    static uint32 down;

    if (!Kit_isButtonDown())
    {
        down = 0;
    }
    else if (down <= DEBOUNCE_MS)
    {
        ++down;
    }
    else
    {
        return FALSE;
    }
    return down == DEBOUNCE_MS;
}

uint32 Kit_now(void)
{
    return ticks;
}

void Kit_waitTick(void)
{
    static uint32 seen;

    /* A tick between the comparison and the wait is noticed one millisecond later. */
    while (ticks == seen)
    {
        __asm__ volatile("wait" ::: "memory");
    }
    ++seen;
}

char *Kit_formatUnsigned(char *text, uint32 value)
{
    uint32 divisor = 1;

    while (value / divisor >= 10)
    {
        divisor *= 10;
    }
    for (; divisor > 0; divisor /= 10)
    {
        *text++ = (char)('0' + value / divisor % 10);
    }
    *text = '\0';
    return text;
}
