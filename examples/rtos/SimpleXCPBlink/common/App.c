/*
 * LED1 blinks with 1 Hz. An XCP master sees the LED and can switch the blinking off.
 *
 * Part of tricore-rs, see LICENSE.
 *
 * Purpose: Keep everything that the three systems have in common in one place.
 * Requirements: None
 * Plans: 48@plans/20270101_184050_rtos-ports-and-xcp-blink.md
 */
#include "App.h"
#include "IfxCpu.h"
#include "IfxPort.h"
#include "IfxScuWdt.h"
#include "KitXcp.h"

/* LED1 connects to ground: low is on. */
#define LED (&MODULE_P00), 5

#define POLLS_PER_EVENT (10 / APP_POLL_MS)

/* CPU1 and CPU2 wait for it. */
IFX_ALIGN(4) IfxCpu_syncEvent cpuSyncEvent = 0;

/* Parameter. An XCP master may change it at any time, and a reset restores this value. */
volatile uint8 ledEnabled = 1;

/* Value for the XCP master: 1 while the LED is on. */
volatile uint8 led;

static void setLed(uint8 on)
{
    IfxPort_setPinState(LED, on ? IfxPort_State_low : IfxPort_State_high);
    led = on;
}

void App_init(void)
{
    IfxScuWdt_disableCpuWatchdog(IfxScuWdt_getCpuWatchdogPassword());
    IfxScuWdt_disableSafetyWatchdog(IfxScuWdt_getSafetyWatchdogPassword());
    IfxCpu_emitEvent(&cpuSyncEvent);
    IfxCpu_waitEvent(&cpuSyncEvent, 1);

    setLed(0);
    IfxPort_setPinModeOutput(LED, IfxPort_OutputMode_pushPull, IfxPort_OutputIdx_general);
    KitXcp_init();
}

void App_blink(void)
{
    setLed(ledEnabled && !led);
}

void App_poll(void)
{
    static uint32 polls;

    KitXcp_poll();
    if (++polls == POLLS_PER_EVENT)
    {
        polls = 0;
        KitXcp_event10ms();
    }
}
