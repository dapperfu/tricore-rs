/*
 * SimpleXCPBlink the way of ChibiOS: chSysInit turns main into the first thread, which goes on with XCP. The
 * other thread has a static working area and sleeps in windows, which does not miss a deadline.
 *
 * Part of tricore-rs, see LICENSE.
 *
 * Requirements: None
 * Plans: 50@plans/20270101_184050_rtos-ports-and-xcp-blink.md
 */
#include "App.h"
#include "ch.h"

static THD_WORKING_AREA(blinkArea, 512);

static THD_FUNCTION(blink, argument)
{
    systime_t next = chVTGetSystemTimeX();

    (void)argument;
    chRegSetThreadName("blink");
    while (true)
    {
        App_blink();
        next = chThdSleepUntilWindowed(next, chTimeAddX(next, TIME_MS2I(APP_BLINK_MS)));
    }
}

void core0_main(void)
{
    App_init();
    chSysInit();
    port_start_tick();

    chThdCreateStatic(blinkArea, sizeof(blinkArea), NORMALPRIO + 1, blink, NULL);
    while (true)
    {
        App_poll();
        chThdSleepMilliseconds(APP_POLL_MS);
    }
}
