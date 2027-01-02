/*
 * SwitchPwmXCP the way of ChibiOS: each thread has event flags, and one of them tells the thread of the LEDs
 * that the button is pressed. A mutex protects CAN. Main becomes the thread with the lowest priority.
 *
 * Part of tricore-rs, see LICENSE.
 *
 * Requirements: None
 * Plans: 63@plans/20270101_190157_rtos-switch-pwm-xcp.md
 */
#include "App.h"
#include "ch.h"

#define PRESSED EVENT_MASK(0)

static THD_WORKING_AREA(buttonArea, 512);
static THD_WORKING_AREA(lightsArea, 512);
static THD_WORKING_AREA(inputsArea, 1024);

static thread_t *lightsThread;
static MUTEX_DECL(can);

void App_lockCan(void)
{
    chMtxLock(&can);
}

void App_unlockCan(void)
{
    chMtxUnlock(&can);
}

static THD_FUNCTION(button, argument)
{
    systime_t next = chVTGetSystemTimeX();

    (void)argument;
    chRegSetThreadName("button");
    while (true)
    {
        if (App_wasPressed())
        {
            chEvtSignal(lightsThread, PRESSED);
        }
        next = chThdSleepUntilWindowed(next, chTimeAddX(next, TIME_MS2I(APP_BUTTON_MS)));
    }
}

static THD_FUNCTION(lights, argument)
{
    (void)argument;
    chRegSetThreadName("lights");
    while (true)
    {
        App_updateLights();
        /* The flags, or 0 after the time. */
        if (chEvtWaitAnyTimeout(PRESSED, TIME_MS2I(APP_LIGHTS_MS)) != 0)
        {
            App_toggleLed();
        }
    }
}

static THD_FUNCTION(inputs, argument)
{
    systime_t next = chVTGetSystemTimeX();

    (void)argument;
    chRegSetThreadName("inputs");
    while (true)
    {
        App_sendInputs();
        next = chThdSleepUntilWindowed(next, chTimeAddX(next, TIME_MS2I(APP_INPUTS_MS)));
    }
}

void core0_main(void)
{
    systime_t next;

    App_init();
    chSysInit();
    port_start_tick();

    lightsThread = chThdCreateStatic(lightsArea, sizeof(lightsArea), NORMALPRIO + 2, lights, NULL);
    chThdCreateStatic(buttonArea, sizeof(buttonArea), NORMALPRIO + 3, button, NULL);
    chThdCreateStatic(inputsArea, sizeof(inputsArea), NORMALPRIO + 1, inputs, NULL);
    next = chVTGetSystemTimeX();
    while (true)
    {
        App_poll();
        next = chThdSleepUntilWindowed(next, chTimeAddX(next, TIME_MS2I(APP_POLL_MS)));
    }
}
