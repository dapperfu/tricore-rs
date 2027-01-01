/*
 * The tick of a system: compare 0 of STM0.
 *
 * Part of tricore-rs, see LICENSE.
 */
#ifndef TC_TICK_H
#define TC_TICK_H

#include <stdint.h>

/* Its interrupt priority, for TC_ENTRY. Higher numbers win. */
#define TC_TICK_PRIORITY 1

/* The first interrupt comes after one period. */
void TcTick_start(uint32_t frequency);

/* First call of the interrupt handler. A late tick does not delay the next ones. */
void TcTick_acknowledge(void);

/* Lower word of the timer, which the tick does not change. */
uint32_t TcTick_counter(void);

#endif
