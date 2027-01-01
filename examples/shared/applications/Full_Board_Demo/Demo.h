/*
 * What the CPUs of Full_Board_Demo share. Each value has one CPU that writes it. With only one CPU, it does
 * the work of CPU1 and CPU2 too.
 *
 * Part of tricore-rs, see LICENSE.
 *
 * Requirements: None
 * Plans: 34@plans/20270101_150600_full-board-demo.md
 * Plans: 40@plans/20270101_180222_tc334-lite-kit-sil.md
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

#define DEMO_HAS_WORKERS (IFXCPU_NUM_MODULES > 1)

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

/* The work of one cycle of CPU1, and that of CPU2. */
void Demo_makeWave(void);
void Demo_smoothPotentiometer(void);

/* Starts the system timer of this CPU and sleeps between its interrupts. */
void Demo_runWorker(Ifx_STM *stm);

/* To be called first in the timer interrupt. */
void Demo_nextCycle(Ifx_STM *stm);

#endif
