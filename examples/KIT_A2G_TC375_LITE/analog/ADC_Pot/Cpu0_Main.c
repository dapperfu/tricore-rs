/*
 * The LEDs show the position of the potentiometer, and the UART its voltage.
 *
 * LED1 is on from one third of the range, LED2 from two thirds. A line such as "pot 2048 1650 mV"
 * goes out when the value moved by more than 1 %, at most every 100 ms.
 *
 * Part of tricore-rs, see LICENSE.
 *
 * Requirements: None
 * Plans: 38@plans/20270101_134256_tc375-lite-kit-examples.md
 */
#include "Kit.h"
#include "KitPot.h"
#include "KitUart.h"

#define REPORT_MS  100
#define MIN_CHANGE (KIT_POT_MAX / 100)

/* Newest result, for the debugger and the SIL test. */
volatile uint32 potValue;

static void report(uint32 value)
{
    char  line[32] = "pot ";
    char *end      = Kit_formatUnsigned(line + 4, value);

    *end++ = ' ';
    Kit_formatUnsigned(end, KitPot_toMillivolts(value));
    KitUart_write(line);
    KitUart_write(" mV\r\n");
}

static boolean isFar(uint32 a, uint32 b)
{
    return (a > b ? a - b : b - a) > MIN_CHANGE;
}

void core0_main(void)
{
    uint32  reported = 0;
    boolean first    = TRUE;

    Kit_init();
    KitUart_init();
    KitPot_init();

    while (1)
    {
        Kit_waitTick();
        potValue = KitPot_read();
        Kit_setLed(Kit_Led_1, potValue >= KIT_POT_MAX / 3);
        Kit_setLed(Kit_Led_2, potValue >= KIT_POT_MAX * 2 / 3);

        if (Kit_now() % REPORT_MS == 0 && (first || isFar(potValue, reported)))
        {
            first    = FALSE;
            reported = potValue;
            report(reported);
        }
    }
}
