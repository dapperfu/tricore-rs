/*
 * What the three CPUs share.
 *
 * Part of tricore-rs, see LICENSE.
 *
 * Requirements: None
 * Plans: 37@plans/20270101_134256_tc375-lite-kit-examples.md
 */
#ifndef BLINK_H
#define BLINK_H

#include "IfxCpu.h"
#include "IfxCpu_Irq.h"
#include "IfxStm.h"

/* Changes of all three pins. Each CPU adds its own while it holds the lock. */
extern volatile uint32 totalToggles;

/* Changes of the pin of each CPU, which only this CPU writes. */
extern volatile uint32 toggles[3];

/* Priority of the timer interrupt, which each CPU has in its own vector table. */
#define BLINK_PRIORITY 1

/* Starts the system timer of this CPU and sleeps. The timer interrupt does the work. */
void Blink_run(Ifx_STM *stm, uint8 pin, uint32 halfPeriodMs);

/* Body of the timer interrupt. */
void Blink_onTimer(Ifx_STM *stm, uint8 pin);

#endif
