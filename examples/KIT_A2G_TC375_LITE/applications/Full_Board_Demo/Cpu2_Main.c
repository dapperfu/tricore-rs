/*
 * CPU2 smooths the potentiometer with a low-pass filter.
 *
 * Part of tricore-rs, see LICENSE.
 *
 * Requirements: None
 * Plans: 34@plans/20270101_150600_full-board-demo.md
 * Plans: 40@plans/20270101_180222_tc334-lite-kit-sil.md
 */
#include "Demo.h"

/* Share of the difference that the filter makes up in a cycle. */
#define FILTER_GAIN 0.25f

volatile float32 potentiometerSmooth;
volatile uint32  cpu2Cycles;

void Demo_smoothPotentiometer(void)
{
    potentiometerSmooth += ((float32)potentiometer - potentiometerSmooth) * FILTER_GAIN;
    ++cpu2Cycles;
}

#if DEMO_HAS_WORKERS

IFX_INTERRUPT(onTimer2, 2, DEMO_TIMER_PRIORITY)
{
    Demo_nextCycle(&MODULE_STM2);
    Demo_smoothPotentiometer();
}

void core2_main(void)
{
    Demo_runWorker(&MODULE_STM2);
}

#endif
