/*
 * Potentiometer of KIT_A2G_TC375_LITE at AN0.
 *
 * Part of tricore-rs, see LICENSE.
 */
#ifndef KIT_POT_H
#define KIT_POT_H

#include "Ifx_Types.h"

#define KIT_POT_MAX 4095u

/* Supply and reference of the converter. */
#define KIT_POT_MILLIVOLTS 3300u

/* Starts conversions that repeat without the CPU. */
void KitPot_init(void);

/* Newest result, 0 to KIT_POT_MAX. */
uint32 KitPot_read(void);

uint32 KitPot_toMillivolts(uint32 value);

#endif
