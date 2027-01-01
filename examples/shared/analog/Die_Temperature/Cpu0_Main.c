/*
 * Temperature of the chip on the UART, once per second. LED2 warns above 100 degrees Celsius.
 *
 * Part of tricore-rs, see LICENSE.
 *
 * Requirements: None
 * Plans: 39@plans/20270101_134256_tc375-lite-kit-examples.md
 */
#include "IfxDts_Dts.h"
#include "Kit.h"
#include "KitUart.h"

#define REPORT_MS       1000
#define WARNING_CELSIUS 100

/* Newest result in degrees Celsius, for the debugger and the SIL test. */
volatile sint32 dieTemperature;

static void report(sint32 celsius)
{
    char line[16];

    Kit_formatUnsigned(line, (uint32)(celsius < 0 ? -celsius : celsius));
    KitUart_write(celsius < 0 ? "die -" : "die ");
    KitUart_write(line);
    KitUart_write(" C\r\n");
}

static sint32 rounded(float32 value)
{
    return (sint32)(value < 0 ? value - 0.5f : value + 0.5f);
}

void core0_main(void)
{
    IfxDts_Dts_Config config;

    Kit_init();
    KitUart_init();

    IfxDts_Dts_initModuleConfig(&config);
    config.lowerTemperatureLimit = -40;
    config.upperTemperatureLimit = 170;
    IfxDts_Dts_initModule(&config);

    while (1)
    {
        Kit_waitTick();
        /* The first result is there long before the 10th millisecond. */
        if (Kit_now() % REPORT_MS == 10)
        {
            dieTemperature = rounded(IfxDts_Dts_getTemperatureCelsius());
            Kit_setLed(Kit_Led_2, dieTemperature > WARNING_CELSIUS);
            report(dieTemperature);
        }
    }
}
