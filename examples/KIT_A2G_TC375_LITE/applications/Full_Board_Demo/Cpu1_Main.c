/*
 * CPU1 makes a sine wave, whose frequency is an XCP parameter.
 *
 * Part of tricore-rs, see LICENSE.
 *
 * Requirements: None
 * Plans: 34@plans/20270101_150600_full-board-demo.md
 */
#include <math.h>
#include "Demo.h"

#define TWO_PI 6.28318531f

volatile float32 wave;
volatile uint32  cpu1Cycles;

IFX_INTERRUPT(onTimer1, 1, DEMO_TIMER_PRIORITY)
{
    static float32 phase; /* 0 to 1 */
    float32        step = waveFrequency * (DEMO_CYCLE_MS / 1000.0f);

    Demo_nextCycle(&MODULE_STM1);
    /* At most half a period fits in a step. Anything that is not a positive number counts as 0. */
    if (step > 0.0f)
    {
        phase += step < 0.5f ? step : 0.5f;
        phase = phase >= 1.0f ? phase - 1.0f : phase;
    }
    wave = sinf(TWO_PI * phase);
    ++cpu1Cycles;
}

void core1_main(void)
{
    Demo_runWorker(&MODULE_STM1);
}
