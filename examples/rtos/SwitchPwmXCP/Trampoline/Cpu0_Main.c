/*
 * SwitchPwmXCP the way of Trampoline, an OSEK system. Three tasks do their work once and end, and alarms
 * activate them. Lights is an extended task: it never ends, and waits for events. One comes from the task of the
 * button, the other from an alarm. A resource protects CAN. All of this is in SwitchPwmXCP.oil.
 *
 * Part of tricore-rs, see LICENSE.
 *
 * Requirements: None
 * Plans: 64@plans/20270101_190157_rtos-switch-pwm-xcp.md
 */
#include "App.h"
#include "tpl_os.h"

DeclareTask(Lights);
DeclareEvent(Pressed);
DeclareEvent(Update);
DeclareResource(Can);

/* The resource has the priority of Inputs. So nothing waits here: the other task does not start. */
void App_lockCan(void)
{
    GetResource(Can);
}

void App_unlockCan(void)
{
    ReleaseResource(Can);
}

TASK(Button)
{
    if (App_wasPressed())
    {
        SetEvent(Lights, Pressed);
    }
    TerminateTask();
}

TASK(Lights)
{
    EventMaskType events;

    while (1)
    {
        WaitEvent(Pressed | Update);
        GetEvent(Lights, &events);
        ClearEvent(events);
        if (events & Pressed)
        {
            App_toggleLed();
        }
        App_updateLights();
    }
}

TASK(Inputs)
{
    App_sendInputs();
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
