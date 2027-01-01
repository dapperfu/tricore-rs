/*
 * BUTTON1 raises a software alarm in the safety management unit, which answers with an interrupt.
 *
 * LED1 blinks as a sign of life. LED2 changes in the interrupt, once for each alarm.
 *
 * Part of tricore-rs, see LICENSE.
 *
 * Requirements: None
 * Plans: 46@plans/20270101_134256_tc375-lite-kit-examples.md
 */
#include "IfxCpu_Irq.h"
#include "IfxScuWdt.h"
#include "IfxSmu.h"
#include "Kit.h"

#define ALARM          IfxSmu_Alarm_Software_Alarm0
#define ALARM_PRIORITY 20
#define HALF_PERIOD_MS 50

/* For the debugger and the SIL test. */
volatile uint32 raisedAlarms;
volatile uint32 handledAlarms;

IFX_INTERRUPT(onAlarm, 0, ALARM_PRIORITY)
{
    if (IfxSmu_getAlarmStatus(ALARM))
    {
        ++handledAlarms;
        Kit_toggleLed(Kit_Led_2);
    }
    /* A new alarm is reported only after both are cleared. */
    IfxSmu_clearAlarmStatus(ALARM);
    IfxSmu_clearAlarmExecutedStatus(IfxSmu_AlarmExecutionStatus_irq0);
}

static void initAlarm(void)
{
    uint16                 password = IfxScuWdt_getSafetyWatchdogPassword();
    volatile Ifx_SRC_SRCR *source   = IfxSmu_getSrcPointer(IfxSmu_InterruptRequest_0);

    IfxSrc_init(source, IfxSrc_Tos_cpu0, ALARM_PRIORITY);
    IfxSrc_enable(source);

    IfxSmu_unlockConfigRegisters();
    /* Interrupt set 0 stands for service request 0 of the SMU. */
    IfxScuWdt_clearSafetyEndinit(password);
    MODULE_SMU.AGC.B.IGCS0 = 1;
    IfxScuWdt_setSafetyEndinit(password);
    IfxSmu_setAlarmAction(ALARM, IfxSmu_InternalAlarmAction_igcs0);
    IfxSmu_lockConfigRegisters();

    /* Most alarms are reported only in this state. */
    IfxSmu_activateRunState();
}

void core0_main(void)
{
    Kit_init();
    initAlarm();

    while (1)
    {
        Kit_waitTick();
        Kit_setLed(Kit_Led_1, Kit_now() / HALF_PERIOD_MS % 2 != 0);
        if (Kit_wasButtonPressed())
        {
            ++raisedAlarms;
            IfxSmu_setAlarmStatus(ALARM);
        }
    }
}
