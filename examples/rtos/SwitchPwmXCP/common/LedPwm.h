/*
 * Brightness of the six LEDs at connector X2 of the Lite Kits, from the GTM with 1 kHz.
 *
 * Each LED connects a pin of X2 through a resistor of 470 ohm to the ground at X2.40, and is lit while the
 * pin is high, as in Blink6.
 *
 * Part of tricore-rs, see LICENSE.
 */
#ifndef LED_PWM_H
#define LED_PWM_H

#include "Ifx_Types.h"

/* LED 0 is at X2.28, LED 1 at X2.30, and LED 5 at X2.38. */
#define LED_PWM_COUNT 6

/* All LEDs are dark until LedPwm_set. */
void LedPwm_init(void);

/* Percent of each period in which the LED is lit. It acts with the next period. Values outside of 0 to 100
 * count as the nearest one, and NaN as 0. */
void LedPwm_set(uint32 led, float32 percent);

#endif
