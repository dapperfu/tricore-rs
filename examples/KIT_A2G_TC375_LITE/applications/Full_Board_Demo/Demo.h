/*
 * What the three CPUs of Full_Board_Demo share. Each value has one CPU that writes it.
 *
 * Part of tricore-rs, see LICENSE.
 *
 * Requirements: None
 * Plans: 34@plans/20270101_150600_full-board-demo.md
 */
#ifndef DEMO_H
#define DEMO_H

#include "IfxCpu.h"
#include "IfxCpu_Irq.h"
#include "IfxStm.h"

/* CPU1 and CPU2 do their work in this cycle. */
#define DEMO_CYCLE_MS 10

/* Priority of the timer interrupt, which each CPU has in its own vector table. */
#define DEMO_TIMER_PRIORITY 1

extern IfxCpu_syncEvent cpuSyncEvent;

/* Written by CPU0. */
extern volatile uint32  potentiometer; /* 0 to 4095 */
extern volatile float32 waveFrequency; /* Hz, an XCP parameter */

/* Written by CPU1. */
extern volatile float32 wave; /* -1 to 1 */
extern volatile uint32  cpu1Cycles;

/* Written by CPU2. */
extern volatile float32 potentiometerSmooth;
extern volatile uint32  cpu2Cycles;

/* Starts the system timer of this CPU and sleeps between its interrupts. */
void Demo_runWorker(Ifx_STM *stm);

/* To be called first in the timer interrupt. */
void Demo_nextCycle(Ifx_STM *stm);

#endif
