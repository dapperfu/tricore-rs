/*
 * Brightness of LED1 of KIT_A2G_TC375_LITE: 1 kHz from channel 4 of GTM TOM1.
 *
 * Part of tricore-rs, see LICENSE.
 */
#ifndef KIT_PWM_H
#define KIT_PWM_H

#include "Ifx_Types.h"

/* LED1 belongs to the timer from now on, so Kit_setLed has no effect on it. */
void KitPwm_init(void);

/* Share of each period in which LED1 is on, 0 to 1000. It acts with the next period. */
void KitPwm_setBrightness(uint32 permille);

#endif
