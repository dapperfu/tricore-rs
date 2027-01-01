/*
 * SimpleXCPBlink the way of Trampoline, an OSEK system: the tasks have no loops. SimpleXCPBlink.oil says which
 * tasks there are and when an alarm activates them. Each one does its work once and ends.
 *
 * Part of tricore-rs, see LICENSE.
 *
 * Requirements: None
 * Plans: 51@plans/20270101_184050_rtos-ports-and-xcp-blink.md
 */
#include "App.h"
#include "tpl_os.h"

TASK(Blink)
{
    App_blink();
    TerminateTask();
}

TASK(Xcp)
{
    App_poll();
    TerminateTask();
}

void core0_main(void)
{
    App_init();
    StartOS(OSDEFAULTAPPMODE);
}
