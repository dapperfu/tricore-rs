/*
 * The watchdog of CPU0 resets the chip when BUTTON1 makes the program hang.
 *
 * LED1 blinks while the program serves the watchdog every 10 ms. After a reset by the watchdog, LED2 is
 * on and the UART says so. The program then goes on as before.
 *
 * Part of tricore-rs, see LICENSE.
 *
 * Requirements: None
 * Plans: 47@plans/20270101_134256_tc375-lite-kit-examples.md
 */
#include "IfxScuRcu.h"
#include "IfxScuWdt.h"
#include "Kit.h"
#include "KitUart.h"

#define TIMEOUT_MS     50
#define SERVICE_MS     10
#define HALF_PERIOD_MS 50

/* Slow clock of the watchdogs: the clock of the peripheral bus divided by 16384. */
#define WATCHDOG_DIVIDER 16384

static uint16 password;

/* The timer counts up to 0xFFFF and then raises an alarm. The SMU turns it into a reset. */
static void startWatchdog(void)
{
    uint32           ticks = (uint32)(IfxScuCcu_getSpbFrequency() * TIMEOUT_MS / 1000 / WATCHDOG_DIVIDER);
    IfxScuWdt_Config config;

    IfxScuWdt_initConfig(&config);
    config.password       = password;
    config.reload         = (uint16)(0x10000u - ticks);
    config.inputFrequency = IfxScu_WDTCON1_IR_divBy16384;
    IfxScuWdt_initCpuWatchdog(&MODULE_SCU.WDTCPU[0], &config);
    IfxScuWdt_enableCpuWatchdog(password);
}

static boolean wasWatchdogReset(void)
{
    IfxScuRcu_ResetCode reset = IfxScuRcu_evaluateReset();

    /* The flag of the power-on stays set until it is cleared, and would hide every later reason. */
    IfxScuRcu_clearColdResetStatus();
    return reset.resetTrigger == IfxScuRcu_Trigger_smu;
}

void core0_main(void)
{
    boolean afterWatchdog = wasWatchdogReset();

    Kit_init();
    KitUart_init();
    KitUart_write(afterWatchdog ? "start after watchdog\r\n" : "start\r\n");
    Kit_setLed(Kit_Led_2, afterWatchdog);

    password = IfxScuWdt_getCpuWatchdogPassword();
    startWatchdog();

    while (1)
    {
        Kit_waitTick();
        Kit_setLed(Kit_Led_1, Kit_now() / HALF_PERIOD_MS % 2 != 0);
        if (Kit_now() % SERVICE_MS == 0)
        {
            IfxScuWdt_serviceCpuWatchdog(password);
        }
        if (Kit_wasButtonPressed())
        {
            KitUart_write("hang\r\n");
            /* The mistake that the watchdog is there for. */
            while (1)
            {}
        }
    }
}
