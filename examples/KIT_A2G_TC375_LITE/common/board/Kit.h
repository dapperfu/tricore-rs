/*
 * Start-up, LEDs, button and the 1 ms tick of KIT_A2G_TC375_LITE.
 *
 * Part of tricore-rs, see LICENSE.
 */
#ifndef KIT_H
#define KIT_H

#include "Ifx_Types.h"

/* Priority of the tick of CPU0. Higher numbers win. */
#define KIT_TICK_PRIORITY 1

typedef enum
{
    Kit_Led_1 = 5, /* P00.5 */
    Kit_Led_2 = 6  /* P00.6 */
} Kit_Led;

/* First call of core0_main: watchdogs off, all CPUs started, LEDs off, button as input, tick on. */
void Kit_init(void);

void    Kit_setLed(Kit_Led led, boolean on);
void    Kit_toggleLed(Kit_Led led);
boolean Kit_isLedOn(Kit_Led led);

/* BUTTON1 as it is now. */
boolean Kit_isButtonDown(void);

/* True once for each press, when the button is down for 10 calls. Call it every millisecond. */
boolean Kit_wasButtonPressed(void);

/* Milliseconds since Kit_init. */
uint32 Kit_now(void);

/* Sleeps until the next millisecond. After a late call the following ones return at once until they
 * caught up, so no millisecond is left out. */
void Kit_waitTick(void);

/* Writes value in decimal, and a terminating zero. Returns the end of the text. */
char *Kit_formatUnsigned(char *text, uint32 value);

#endif
