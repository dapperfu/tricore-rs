/*
 * One CPU does several jobs: a table says which function runs how often.
 *
 * LED1 blinks, the potentiometer is smoothed, and the load of the CPU is on the UART once per second.
 * BUTTON1 switches a job on that needs 6 ms of every 10 ms. LED2 warns while the load is above 50 %.
 *
 * A job runs to its end before the next one starts, so they share data without locks. One that takes
 * longer than a millisecond delays the others, and they then catch up: none of their calls is lost.
 *
 * Part of tricore-rs, see LICENSE.
 *
 * Requirements: None
 * Plans: 35@plans/20270101_182630_examples-sorted-by-board.md
 */
#include "IfxStm.h"
#include "Kit.h"
#include "KitPot.h"
#include "KitUart.h"

#define LOAD_WINDOW_MS  100
#define WARNING_PERCENT 50
#define HEAVY_MS        6

typedef struct
{
    void (*run)(void);
    uint32 periodMs;
    uint32 offsetMs; /* Different offsets keep the jobs out of the same millisecond. */
} Task;

/* For the debugger and the SIL test. */
volatile uint32 loadPercent;
volatile uint32 potSmooth;
volatile uint32 blinkRuns;
volatile uint32 filterRuns;
volatile uint32 heavyRuns;

static boolean heavyOn;
static uint32  busyTicks;

static void readButton(void)
{
    if (Kit_wasButtonPressed())
    {
        heavyOn = !heavyOn;
    }
}

static void smoothPotentiometer(void)
{
    static uint32 sum; /* Four times the result, so that no part of a step is lost. */

    sum += KitPot_read() - sum / 4;
    potSmooth = sum / 4;
    ++filterRuns;
}

static void blink(void)
{
    Kit_toggleLed(Kit_Led_1);
    ++blinkRuns;
}

/* Stands for a calculation that needs much time. */
static void calculate(void)
{
    if (heavyOn)
    {
        IfxStm_waitTicks(&MODULE_STM0, (uint32)IfxStm_getTicksFromMilliseconds(&MODULE_STM0, HEAVY_MS));
        ++heavyRuns;
    }
}

static void measureLoad(void)
{
    uint32 window = (uint32)IfxStm_getTicksFromMilliseconds(&MODULE_STM0, LOAD_WINDOW_MS);

    loadPercent = (uint32)(((uint64)busyTicks * 100 + window / 2) / window);
    busyTicks   = 0;
    Kit_setLed(Kit_Led_2, loadPercent > WARNING_PERCENT);
}

static void report(void)
{
    char text[12];

    Kit_formatUnsigned(text, loadPercent);
    KitUart_write("load ");
    KitUart_write(text);
    KitUart_write(" %\r\n");
}

static const Task tasks[] = {
    {readButton, 1, 0},
    {smoothPotentiometer, 5, 1},
    {calculate, 10, 2},
    {blink, 50, 9},
    {measureLoad, LOAD_WINDOW_MS, 0},
    {report, 1000, 999},
};

void core0_main(void)
{
    uint32 now;

    Kit_init();
    KitPot_init();
    KitUart_init();

    /* Counts every millisecond, also those that pass while a job runs. */
    for (now = 1;; ++now)
    {
        uint32 begin;
        uint32 i;

        Kit_waitTick();
        begin = IfxStm_getLower(&MODULE_STM0);
        for (i = 0; i < sizeof(tasks) / sizeof(tasks[0]); ++i)
        {
            if (now % tasks[i].periodMs == tasks[i].offsetMs)
            {
                tasks[i].run();
            }
        }
        busyTicks += IfxStm_getLower(&MODULE_STM0) - begin;
    }
}
